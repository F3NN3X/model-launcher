//! Models on Hugging Face: searching, listing a repository's files, and
//! reading them.

use std::{io::Read, sync::LazyLock, time::Duration};

use anyhow::{Context as _, Result};
use serde::Deserialize;
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig, TlsProvider},
};

use crate::{
    engine::Engine,
    packs,
    transfer::{Permanent, Wanted},
};

const SITE: &str = "https://huggingface.co";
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

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repo {
    pub id: String,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub likes: u64,
    /// ISO 8601, so it starts with the date.
    #[serde(default)]
    pub last_modified: String,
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
        (engine == Engine::Basalt || is_fork == (engine == Engine::NinferAll))
            && self
                .siblings
                .iter()
                .any(|file| packs::is_for(engine, &file.path))
    }

    pub fn page(&self) -> String {
        format!("{SITE}/{}", self.id)
    }
}

/// The most downloaded models for `engine`, whose names hold `text`.
pub fn search(engine: Engine, text: &str) -> Result<Vec<Repo>> {
    let mut request = AGENT
        .get(format!("{SITE}/api/models"))
        .query("filter", engine.extension())
        .query("sort", "downloads")
        .query("direction", "-1")
        .query("limit", "300");
    for field in ["downloads", "likes", "lastModified", "tags", "siblings"] {
        request = request.query("expand[]", field);
    }
    if !text.is_empty() {
        request = request.query("search", text);
    }
    let answer = request.call().context("ask Hugging Face")?;
    let repos = read_repos(answer.into_body().into_reader())?;
    Ok(repos.into_iter().filter(|r| r.suits(engine)).collect())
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
    let answer = AGENT
        .get(format!("{SITE}/api/models/{repo}/tree/main"))
        .query("recursive", "true")
        .call()
        .context("ask Hugging Face")?;
    read_files(engine, repo, answer.into_body().into_reader())
}

fn read_files(engine: Engine, repo: &str, json: impl Read) -> Result<Vec<Wanted>> {
    let entries: Vec<Entry> =
        serde_json::from_reader(json).context("read Hugging Face's answer")?;
    Ok(entries
        .into_iter()
        .filter(|entry| packs::is_for(engine, &entry.path))
        .filter_map(|entry| {
            Some(Wanted {
                repo: repo.into(),
                file: packs::local_name(repo, &entry.path)?,
                path: entry.path,
                bytes: entry.size,
                sha256: entry.lfs?.oid,
            })
        })
        .collect())
}

/// Read `wanted` from byte `from` on.
pub fn open(wanted: &Wanted, from: u64) -> Result<Box<dyn Read>> {
    let path = wanted
        .path
        .replace('%', "%25")
        .replace('#', "%23")
        .replace('?', "%3F")
        .replace(' ', "%20");
    let answer = AGENT
        .get(format!("{SITE}/{}/resolve/main/{path}", wanted.repo))
        .header("Range", format!("bytes={from}-"))
        .call()
        .map_err(|err| match err {
            ureq::Error::StatusCode(401 | 403) => {
                Permanent("Hugging Face only gives this file to signed-in users".into()).into()
            }
            ureq::Error::StatusCode(404) => {
                Permanent("The file is no longer on Hugging Face".into()).into()
            }
            err => anyhow::Error::from(err),
        })?;
    if from > 0 && answer.status() != 206 {
        return Err(Permanent("Hugging Face did not continue the download".into()).into());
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
            }]
        );
    }
}
