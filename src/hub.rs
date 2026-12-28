//! Models on Hugging Face: searching, listing a repository's files, and
//! reading them.

use std::{
    cmp::Reverse,
    collections::HashMap,
    io::Read,
    sync::{
        LazyLock, PoisonError, RwLock,
        atomic::{AtomicU32, Ordering::Relaxed},
    },
    time::Duration,
};

use anyhow::{Context as _, Result};
use serde::Deserialize;
use ureq::{
    Agent, Body, RequestBuilder,
    http::Response,
    tls::{RootCerts, TlsConfig, TlsProvider},
    typestate::WithoutBody,
};

mod filter;

pub use filter::{Ability, Filter, Hardware, Pick, Sort};

use crate::{
    engine::Engine,
    launch::HEAD,
    packs,
    transfer::{Part, Permanent, Wanted},
};

/// Far more than there are, in case the answer never ends.
const MAX_PAGES: usize = 10;
const FIELDS: [&str; 8] = [
    "downloads",
    "downloadsAllTime",
    "likes",
    "lastModified",
    "createdAt",
    "gated",
    "tags",
    "siblings",
];
const SITE: &str = "https://huggingface.co";
/// The [`Permanent`] error for something that is not, or no longer, there.
pub const GONE: &str = "The file is no longer there";
/// A stalled download starts again from where it was after this.
const BODY_LIMIT: Duration = Duration::from_secs(120);

/// Windows' own TLS, so it trusts what the browser trusts.
static AGENT: LazyLock<Agent> = LazyLock::new(|| {
    Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(BODY_LIMIT))
        .build()
        .into()
});

/// The user's token, for models that are not open to all.
static TOKEN: RwLock<Option<String>> = RwLock::new(None);

pub fn set_token(token: Option<String>) {
    *TOKEN.write().unwrap_or_else(PoisonError::into_inner) = token;
}

fn token() -> Option<String> {
    TOKEN.read().unwrap_or_else(PoisonError::into_inner).clone()
}

type Request = RequestBuilder<WithoutBody>;

/// Ask Hugging Face, with the token if there is one. A token it does not accept
/// is refused for open models too, so those are asked for again without. `ureq`
/// does not pass the token on to other sites.
fn call(request: impl Fn() -> Request) -> Result<Response<Body>, ureq::Error> {
    let Some(token) = token() else {
        return request().call();
    };
    match request()
        .header("Authorization", format!("Bearer {token}"))
        .call()
    {
        Err(ureq::Error::StatusCode(401)) => request().call(),
        answer => answer,
    }
}

/// Whether `text` could be a token, and is safe to send as one.
pub fn is_token(text: &str) -> bool {
    text.starts_with("hf_") && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The name of the account that `token` is of; `None` if it is not accepted.
pub fn account(token: &str) -> Result<Option<String>> {
    #[derive(Deserialize)]
    struct Account {
        name: String,
    }
    let answer = AGENT
        .get(format!("{SITE}/api/whoami-v2"))
        .header("Authorization", format!("Bearer {token}"))
        .call();
    match answer {
        Ok(answer) => {
            let account: Account = serde_json::from_reader(answer.into_body().into_reader())
                .context("read Hugging Face's answer")?;
            Ok(Some(account.name))
        }
        Err(ureq::Error::StatusCode(401 | 403)) => Ok(None),
        Err(err) => Err(err).context("ask Hugging Face"),
    }
}

/// Requests left, by the last answer that said so.
static LEFT: AtomicU32 = AtomicU32::new(u32::MAX);

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repo {
    pub id: String,
    /// In the last 30 days.
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub downloads_all_time: u64,
    #[serde(default)]
    pub likes: u64,
    /// ISO 8601, so these start with the date, and sort by it.
    #[serde(default)]
    pub last_modified: String,
    #[serde(default)]
    pub created_at: String,
    /// False, or how access is given: "auto" or "manual".
    #[serde(default)]
    gated: serde_json::Value,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    siblings: Vec<Sibling>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Sibling {
    #[serde(rename = "rfilename")]
    path: String,
}

impl Repo {
    /// Whether it has files for `engine`. Both ninfers use the same file type,
    /// and only the name or a tag tells which are made for the fork.
    fn suits(&self, engine: Engine) -> bool {
        let fork = "ninfer-all";
        let is_fork = self.id.to_lowercase().contains(fork) || self.tags.iter().any(|t| t == fork);
        (!engine.is_ninfer() || is_fork == (engine == Engine::NinferAll))
            && self
                .siblings
                .iter()
                .any(|file| packs::is_for(engine, &file.path))
    }

    /// Whether its makers say that it was made to refuse less.
    pub fn is_uncensored(&self) -> bool {
        const SIGNS: [&str; 6] = [
            "abliterat",
            "uncensor",
            "heretic",
            "decensor",
            "unbound",
            "unfilter",
        ];
        let says_so = |text: &str| {
            let text = text.to_lowercase();
            SIGNS.iter().any(|sign| text.contains(sign))
        };
        // What it was made from does not count, as that is also a tag.
        says_so(&self.id) || self.tags.iter().any(|t| !t.contains(':') && says_so(t))
    }

    /// Whether it makes text searchable. The tag for that is also used for
    /// speech, pictures and models that chat.
    fn embeds(&self) -> bool {
        const NAMES: [&str; 6] = ["embed", "bge-", "gte-", "e5-", "minilm", "sentence"];
        let id = self.id.to_lowercase();
        let others = [
            "automatic-speech-recognition",
            "text-to-speech",
            "text-generation",
        ];
        !self.has_tag(&others)
            && (self.has_tag(&["sentence-similarity", "sentence-transformers"])
                || NAMES.iter().any(|name| id.contains(name)))
    }

    fn has_tag(&self, tags: &[&str]) -> bool {
        self.tags.iter().any(|tag| tags.contains(&tag.as_str()))
    }

    /// Whether one has to sign in and ask for access.
    pub fn is_gated(&self) -> bool {
        self.gated.is_string()
    }

    pub fn page(&self) -> String {
        format!("{SITE}/{}", self.id)
    }
}

/// The models for `engine`, in the order `sort` asks for. There are far too many
/// `.gguf` ones to load, so those are the first ones whose names hold `text`,
/// and only those that chat, or with `embeds` that make text searchable.
pub fn list(engine: Engine, sort: Sort, embeds: bool, text: &str) -> Result<Vec<Repo>> {
    if engine == Engine::Relic {
        return RELIC.iter().map(|id| repo(id)).collect();
    }
    let is_huge = engine == Engine::LlamaCpp;
    let kind = match engine {
        Engine::LlamaCpp if embeds => "gguf,feature-extraction",
        // Leaves out those for pictures and the like.
        Engine::LlamaCpp => "gguf,conversational",
        _ => engine.extension(),
    };
    let first = || {
        let request = AGENT
            .get(format!("{SITE}/api/models"))
            .query("filter", kind)
            .query("sort", sort.key())
            .query("direction", "-1")
            .query("limit", "1000");
        let request = match text {
            "" => request,
            text => request.query("search", text),
        };
        FIELDS
            .iter()
            .fold(request, |request, field| request.query("expand[]", field))
    };
    let mut repos = Vec::new();
    let mut answer = call(first).context("ask Hugging Face")?;
    for _ in 0..if is_huge { 1 } else { MAX_PAGES } {
        let next = answer
            .headers()
            .get("link")
            .and_then(|link| next_page(link.to_str().ok()?));
        repos.extend(read_repos(answer.into_body().into_reader())?);
        let Some(next) = next else { break };
        answer = call(|| AGENT.get(&next)).context("ask Hugging Face")?;
    }
    repos.retain(|repo| repo.suits(engine));
    if embeds {
        repos.retain(Repo::embeds);
    }
    if sort == Sort::DownloadsAllTime {
        repos.sort_by_key(|repo| Reverse(repo.downloads_all_time));
    }
    Ok(repos)
}

/// What strata-relic was made and measured with: its models, then the n-gram
/// table and the draft model that go with them. There are hundreds of other
/// versions of the model, of which nobody has said that they run.
const RELIC: [&str; 4] = [
    "ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF",
    "SC117/Qwen4-35B-A3B-abliterated-GSQ-RCO-GGUF",
    "unsloth/Qwen4-35B-A3B-GGUF",
    "KyokoTanaami/Universal-Qwen4-35B-A3B-DFlash2",
];

fn repo(id: &str) -> Result<Repo> {
    let request = || {
        let request = AGENT.get(format!("{SITE}/api/models/{id}"));
        FIELDS
            .iter()
            .fold(request, |request, field| request.query("expand[]", field))
    };
    let answer = call(request).context("ask Hugging Face")?;
    serde_json::from_reader(answer.into_body().into_reader()).context("read Hugging Face's answer")
}

/// The address of the next page in a `Link` header, if it is Hugging Face's.
fn next_page(link: &str) -> Option<String> {
    let (address, rel) = link.trim().strip_prefix('<')?.split_once('>')?;
    (rel.contains("\"next\"") && address.starts_with(&format!("{SITE}/")))
        .then(|| address.to_string())
}

fn read_repos(json: impl Read) -> Result<Vec<Repo>> {
    serde_json::from_reader(json).context("read Hugging Face's answer")
}

#[derive(Deserialize)]
struct Entry {
    path: String,
    size: u64,
    lfs: Option<Lfs>,
}

#[derive(Deserialize)]
struct Lfs {
    /// The file's SHA-256.
    oid: String,
}

/// The files in `repo` that `engine` can use.
pub fn files(engine: Engine, repo: &str) -> Result<Vec<Wanted>> {
    let answer = call(|| {
        AGENT
            .get(format!("{SITE}/api/models/{repo}/tree/main"))
            .query("recursive", "true")
    })
    .context("ask Hugging Face")?;
    let headers = answer.headers().get("ratelimit");
    if let Some(limit) = headers.and_then(|limit| limit.to_str().ok()) {
        LEFT.store(requests_left(limit), Relaxed);
    }
    read_files(engine, repo, answer.into_body().into_reader())
}

/// Whether few enough requests are left that only what the user asks for
/// should use them. Hugging Face allows 500 in five minutes.
pub fn is_running_low() -> bool {
    LEFT.load(Relaxed) < 60
}

/// From a header such as `"api";r=490;t=109`.
fn requests_left(limit: &str) -> u32 {
    limit
        .split(';')
        .find_map(|part| part.trim().strip_prefix("r=")?.parse().ok())
        .unwrap_or(u32::MAX)
}

fn read_files(engine: Engine, repo: &str, json: impl Read) -> Result<Vec<Wanted>> {
    let entries: Vec<Entry> =
        serde_json::from_reader(json).context("read Hugging Face's answer")?;
    let by_path: HashMap<&str, &Entry> = entries.iter().map(|e| (e.path.as_str(), e)).collect();
    let part = |path: &String| {
        let entry = by_path.get(path.as_str())?;
        Some(Part {
            bytes: entry.size,
            sha256: entry.lfs.as_ref()?.oid.clone(),
        })
    };
    Ok(entries
        .iter()
        .filter(|entry| packs::is_for(engine, &entry.path))
        .filter_map(|entry| {
            let Part { bytes, sha256 } = part(&entry.path)?;
            // One that lacks a part is of no use.
            let later = match engine {
                // All that it reads of the model is in the first.
                Engine::Relic => Vec::new(),
                _ => packs::later_parts(&entry.path),
            };
            Some(Wanted {
                repo: repo.into(),
                file: packs::local_name(repo, &entry.path)?,
                path: entry.path.clone(),
                bytes,
                sha256,
                replaces: false,
                later: later.iter().map(part).collect::<Option<_>>()?,
            })
        })
        .collect())
}

/// Whether `text` is the name of a repository, and nothing that would lead
/// elsewhere.
pub fn is_repo(text: &str) -> bool {
    let is_plain = |part: &str| {
        !part.is_empty()
            && !part.starts_with('.')
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    text.split_once('/')
        .is_some_and(|(owner, name)| is_plain(owner) && is_plain(name))
}

/// What Hugging Face knows about `repo`, as JSON.
pub fn about(repo: &str) -> Result<String> {
    let answer = call(|| AGENT.get(format!("{SITE}/api/models/{repo}")));
    read_text(answer.context("ask Hugging Face")?)
}

/// A short text file of `repo`; `None` without it, or if it is not open to all.
pub fn small_file(repo: &str, file: &str) -> Result<Option<String>> {
    match call(|| AGENT.get(format!("{SITE}/{repo}/resolve/main/{file}"))) {
        Ok(answer) => read_text(answer).map(Some),
        Err(ureq::Error::StatusCode(401 | 403 | 404)) => Ok(None),
        Err(err) => Err(err).context("ask Hugging Face"),
    }
}

fn read_text(answer: Response<Body>) -> Result<String> {
    const LONGEST: u64 = 8 << 20;
    let mut text = String::new();
    let body = answer.into_body().into_reader();
    body.take(LONGEST).read_to_string(&mut text)?;
    Ok(text)
}

/// The start of a file, which tells its format.
pub fn head(wanted: &Wanted) -> Result<[u8; HEAD]> {
    let mut head = [0; HEAD];
    read_range(wanted, &format!("bytes=0-{}", HEAD - 1), 0)?.read_exact(&mut head)?;
    Ok(head)
}

/// Read `wanted` from byte `from` on.
pub fn open(wanted: &Wanted, from: u64) -> Result<Box<dyn Read>> {
    read_range(wanted, &format!("bytes={from}-"), from)
}

fn read_range(wanted: &Wanted, range: &str, from: u64) -> Result<Box<dyn Read>> {
    let path = wanted
        .path
        .replace('%', "%25")
        .replace('#', "%23")
        .replace('?', "%3F")
        .replace(' ', "%20");
    let url = format!("{SITE}/{}/resolve/main/{path}", wanted.repo);
    let answer = call(|| AGENT.get(&url).header("Range", range));
    if let Err(ureq::Error::StatusCode(401 | 403)) = answer {
        let why = if token().is_some() {
            "Your Hugging Face account may not load this model yet. Ask for access on its web page, then try again"
        } else {
            "This model is not open to all. Add a Hugging Face token in Settings, and ask for access on the model's web page"
        };
        return Err(Permanent(why.into()).into());
    }
    read_from(answer, from)
}

/// Read what is at `url` from byte `from` on.
pub fn open_url(url: &str, from: u64) -> Result<Box<dyn Read>> {
    let answer = AGENT
        .get(url)
        .header("Range", format!("bytes={from}-"))
        .call();
    read_from(answer, from)
}

fn read_from(answer: Result<Response<Body>, ureq::Error>, from: u64) -> Result<Box<dyn Read>> {
    let answer = answer.map_err(|err| match err {
        ureq::Error::StatusCode(401 | 403) => {
            Permanent("The site did not allow this".into()).into()
        }
        ureq::Error::StatusCode(404) => Permanent(GONE.into()).into(),
        err => anyhow::Error::from(err),
    })?;
    if from > 0 && answer.status() != 206 {
        return Err(Permanent("The site did not continue the download".into()).into());
    }
    Ok(Box::new(answer.into_body().into_reader()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repositories_go_to_the_engine_they_are_made_for() {
        let json = r#"[
            {"id": "a/M-NInfer", "downloads": 5, "likes": 1, "lastModified": "2026-12-19T11:58:34.000Z",
             "tags": ["ninfer"], "siblings": [{"rfilename": "README.md"}, {"rfilename": "m.ninfer"}]},
            {"id": "b/M-NInfer-all", "tags": ["ninfer"], "siblings": [{"rfilename": "m.ninfer"}]},
            {"id": "c/M", "tags": ["ninfer", "ninfer-all"], "siblings": [{"rfilename": "m.ninfer"}]},
            {"id": "d/Empty-NInfer", "tags": ["ninfer"], "siblings": [{"rfilename": "README.md"}]}
        ]"#;
        let repos = read_repos(json.as_bytes()).unwrap();
        let ids = |engine| -> Vec<_> {
            repos
                .iter()
                .filter(|r| r.suits(engine))
                .map(|r| r.id.as_str())
                .collect()
        };
        assert_eq!(ids(Engine::Ninfer), ["a/M-NInfer"]);
        assert_eq!(ids(Engine::NinferAll), ["b/M-NInfer-all", "c/M"]);
        assert!(ids(Engine::Basalt).is_empty());
    }

    #[test]
    fn further_pages_are_only_read_from_the_same_site() {
        let next = "<https://huggingface.co/api/models?cursor=x>; rel=\"next\"";
        assert_eq!(
            next_page(next).unwrap(),
            "https://huggingface.co/api/models?cursor=x"
        );
        assert_eq!(
            next_page("<https://huggingface.co.evil/x>; rel=\"next\""),
            None
        );
        assert_eq!(next_page("<https://huggingface.co/x>; rel=\"prev\""), None);
    }

    #[test]
    fn gated_models_and_tokens_are_recognised() {
        let json =
            r#"[{"id": "a/b", "gated": "manual"}, {"id": "a/c", "gated": false}, {"id": "a/d"}]"#;
        let gated: Vec<_> = read_repos(json.as_bytes())
            .unwrap()
            .iter()
            .map(Repo::is_gated)
            .collect();
        assert_eq!(gated, [true, false, false]);
        assert!(is_token("hf_AbC123"));
        assert!(!is_token("hf_a b") && !is_token("hf_a\r\nX: y") && !is_token("sk-1"));
    }

    #[test]
    fn only_names_of_repositories_are_asked_for() {
        assert!(is_repo("Qwen/Qwen3.8-27B"));
        for bad in ["Qwen", "a/b/c", "../b", "a/b?x", "a/", "a/b c"] {
            assert!(!is_repo(bad), "{bad}");
        }
    }

    #[test]
    fn the_requests_left_are_read() {
        assert_eq!(requests_left("\"api\";r=49;t=109"), 49);
        assert_eq!(requests_left("other"), u32::MAX);
    }

    #[test]
    fn only_whole_model_files_are_listed() {
        let json = r#"[
            {"type": "file", "path": "README.md", "size": 10},
            {"type": "directory", "path": "sub", "size": 0},
            {"type": "file", "path": "sub/M.basalt", "size": 99, "lfs": {"oid": "ab", "size": 99}},
            {"type": "file", "path": "pointer.basalt", "size": 9}
        ]"#;
        let files = read_files(Engine::Basalt, "o/r", json.as_bytes()).unwrap();
        assert_eq!(
            files,
            [Wanted {
                repo: "o/r".into(),
                path: "sub/M.basalt".into(),
                file: "M.basalt".into(),
                bytes: 99,
                sha256: "ab".into(),
                replaces: false,
                later: Vec::new(),
            }]
        );
    }

    #[test]
    fn a_model_in_parts_is_listed_once_and_only_whole() {
        let entry = |path: &str, size: u64| {
            format!(r#"{{"path": "{path}", "size": {size}, "lfs": {{"oid": "{size}"}}}}"#)
        };
        let json = format!(
            "[{},{},{}]",
            entry("Q4/M-Q4-00001-of-00002.gguf", 20),
            entry("Q4/M-Q4-00002-of-00002.gguf", 5),
            entry("Q8/M-Q8-00001-of-00002.gguf", 40),
        );
        let files = read_files(Engine::LlamaCpp, "o/r", json.as_bytes()).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!((files[0].size(), files[0].later.len()), (25, 1));
        assert_eq!(files[0].file, "M-Q4-00001-of-00002.gguf");
    }
}
