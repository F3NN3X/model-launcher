//! Keeps other apps pointed at the server.
//!
//! Every model is reached at one address, so an app needs one entry, a provider
//! called `local`, with the models under their names. This app owns that entry
//! and rewrites it when the port, a name, the context or vision changes;
//! everything else in the file, comments included, stays as it was.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, bail};
use jsonc_parser::{
    ParseOptions,
    cst::{CstInputValue, CstNode, CstObject, CstRootNode},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{files, launch::HOST};

const PROVIDER: &str = "local";
/// Basalt takes any key, but the apps want one that is not empty.
pub const KEY: &str = "local";
/// Kept free for the answer; the limit the apps' older local entries use.
pub const MAX_OUTPUT: u32 = 32_768;

/// What an app has to know about the server.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalModel {
    /// The name that it is served as; see `Config::id_of`.
    pub id: String,
    pub port: u16,
    pub context: u32,
    pub vision: bool,
    /// It only makes text searchable, which few apps have a use for.
    pub embeds: bool,
}

impl LocalModel {
    pub fn v1(&self) -> String {
        format!("http://{HOST}:{}/v1", self.port)
    }

    fn input(&self) -> Value {
        if self.vision {
            json!(["text", "image"])
        } else {
            json!(["text"])
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum App {
    OpenCode,
    Pi,
    Zed,
    VsCode,
    Continue,
    Cline,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Its settings do not exist.
    NotFound,
    Current,
    Outdated,
    Unreadable(String),
}

impl App {
    pub const ALL: [Self; 6] = [
        Self::OpenCode,
        Self::Pi,
        Self::Zed,
        Self::VsCode,
        Self::Continue,
        Self::Cline,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::OpenCode => "OpenCode",
            Self::Pi => "pi",
            Self::Zed => "Zed",
            Self::VsCode => "VS Code",
            Self::Continue => "Continue",
            Self::Cline => "Cline",
        }
    }

    fn path(self) -> PathBuf {
        let (home, roaming) = (files::home(), files::roaming());
        match self {
            Self::OpenCode => {
                let dir = home.join(".config").join("opencode");
                let jsonc = dir.join("opencode.jsonc");
                if jsonc.exists() && !dir.join("opencode.json").exists() {
                    jsonc
                } else {
                    dir.join("opencode.json")
                }
            }
            Self::Pi => home.join(".pi").join("agent").join("models.json"),
            Self::Zed => roaming.join("Zed").join("settings.json"),
            Self::VsCode => roaming
                .join("Code")
                .join("User")
                .join("chatLanguageModels.json"),
            // One file for each model.
            Self::Continue => home.join(".continue").join("models"),
            Self::Cline => home
                .join(".cline")
                .join("data")
                .join("settings")
                .join("models.json"),
        }
    }

    /// Whether the app has been used here.
    fn is_here(self) -> bool {
        let path = self.path();
        let beside = |names: &[&str]| {
            let dir = path.parent();
            dir.is_some_and(|dir| names.iter().any(|name| dir.join(name).is_file()))
        };
        match self {
            Self::Continue => beside(&["config.yaml", "config.json", "config.ts"]),
            // It makes the file for its own models only when there is one.
            Self::Cline => path.exists() || beside(&["providers.json"]),
            _ => path.exists(),
        }
    }

    pub fn state(self, models: &[LocalModel]) -> State {
        if !self.is_here() {
            return State::NotFound;
        }
        match self.changes(models) {
            Ok(changes) if changes.is_empty() => State::Current,
            Ok(_) => State::Outdated,
            Err(err) => State::Unreadable(format!("{err:#}")),
        }
    }

    /// Bring the app's entry up to date; whether that changed anything. An app
    /// that is not here is left alone.
    pub fn update(self, models: &[LocalModel]) -> Result<bool> {
        if !self.is_here() {
            return Ok(false);
        }
        let changes = self.changes(models)?;
        for (path, text) in &changes {
            let Some(text) = text else {
                fs::remove_file(path).with_context(|| format!("delete {}", path.display()))?;
                continue;
            };
            // The file as it was before this app first touched it.
            let backup = path.with_extension("json.before-model-launcher");
            if self != Self::Continue && path.exists() && !backup.exists() {
                fs::copy(path, &backup).with_context(|| format!("back up {}", path.display()))?;
            }
            files::write_atomic(path, text)?;
        }
        Ok(!changes.is_empty())
    }

    /// The files that are not right yet, with their new text; `None` for one
    /// that is too many.
    fn changes(self, models: &[LocalModel]) -> Result<Vec<(PathBuf, Option<String>)>> {
        let path = self.path();
        let chats: Vec<LocalModel> = models.iter().filter(|m| !m.embeds).cloned().collect();
        if self != Self::Continue && chats.is_empty() {
            return Ok(Vec::new());
        }
        if self == Self::Continue {
            return continue_changes(&path, models);
        }
        let read = || format!("read {}", path.display());
        let text = match fs::read_to_string(&path) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => "{}".into(),
            text => text.with_context(read)?,
        };
        let updated = self.updated(&text, &chats).with_context(read)?;
        Ok(updated
            .into_iter()
            .map(|text| (path.clone(), Some(text)))
            .collect())
    }

    fn updated(self, text: &str, models: &[LocalModel]) -> Result<Option<String>> {
        let root = CstRootNode::parse(text, &ParseOptions::default())?;
        let old = self.served_as(&root);
        let entry = self.entry(models);
        let changed = match self {
            Self::OpenCode => set_provider(&root, &["provider"], entry)?,
            Self::Pi => set_provider(&root, &["providers"], entry)?,
            Self::Zed => set_provider(&root, &["language_models", "openai_compatible"], entry)?,
            Self::VsCode => set_vs_code(&root, entry)?,
            Self::Cline => {
                let all = root.object_value_or_create();
                if let Some(all) = all.filter(|all| all.get("version").is_none()) {
                    all.append("version", CstInputValue::Number("1".into()));
                }
                set_provider(&root, &["providers"], entry)?
            }
            Self::Continue => false,
        };
        let new = models.first().map(|model| model.id.as_str());
        if let (Some(old), Some(new)) = (old, new)
            && old != new
        {
            self.follow_name(&root, &old, new);
        }
        Ok(changed.then(|| root.to_string()))
    }

    /// The model's name in the entry that is there now.
    fn served_as(self, root: &CstRootNode) -> Option<String> {
        let all = root.to_serde_value()?;
        match self {
            Self::OpenCode => {
                let models = all["provider"][PROVIDER]["models"].as_object()?;
                models.keys().next().cloned()
            }
            Self::Zed => {
                let entry = &all["language_models"]["openai_compatible"][PROVIDER];
                Some(entry["available_models"][0]["name"].as_str()?.into())
            }
            // These keep the model that is picked elsewhere.
            Self::Pi | Self::VsCode | Self::Continue | Self::Cline => None,
        }
    }

    /// Where the file picks the model by its `old` name, pick the new one.
    fn follow_name(self, root: &CstRootNode, old: &str, new: &str) {
        let Some(all) = root.object_value() else {
            return;
        };
        let rename = |object: &CstObject, key: &str, from: String, to: String| {
            if let Some(prop) = object.get(key)
                && prop.value().is_some_and(|now| is_same(&now, &json!(from)))
            {
                prop.set_value(CstInputValue::String(to));
            }
        };
        match self {
            Self::OpenCode => {
                for key in ["model", "small_model"] {
                    let full = |name: &str| format!("{PROVIDER}/{name}");
                    rename(&all, key, full(old), full(new));
                }
            }
            Self::Zed => {
                let picked = all
                    .object_value("agent")
                    .and_then(|agent| agent.object_value("default_model"));
                if let Some(picked) = picked
                    && picked
                        .get("provider")
                        .and_then(|prop| prop.value())
                        .is_some_and(|now| is_same(&now, &json!(PROVIDER)))
                {
                    rename(&picked, "model", old.into(), new.into());
                }
            }
            Self::Pi | Self::VsCode | Self::Continue | Self::Cline => {}
        }
    }

    /// The provider with all `models`, which have one address.
    fn entry(self, models: &[LocalModel]) -> Value {
        let url = models.first().map(LocalModel::v1).unwrap_or_default();
        let list: Vec<Value> = models.iter().map(|model| self.model(model)).collect();
        // Where the list is an object, by name.
        let named = || -> Value {
            let names = models.iter().map(|model| model.id.clone());
            Value::Object(names.zip(list.clone()).collect())
        };
        match self {
            Self::OpenCode => json!({
                "npm": "@ai-sdk/openai-compatible",
                "name": "Local server",
                "options": { "baseURL": url, "apiKey": KEY },
                "models": named(),
            }),
            Self::Pi => json!({
                "baseUrl": url,
                "api": "openai-completions",
                "apiKey": KEY,
                "compat": { "supportsDeveloperRole": false },
                "models": list,
            }),
            Self::Zed => json!({ "api_url": url, "available_models": list }),
            Self::VsCode => json!({
                "name": PROVIDER,
                "vendor": "customendpoint",
                "apiKey": KEY,
                "apiType": "chat-completions",
                "models": list,
            }),
            Self::Cline => json!({
                "provider": {
                    "name": "Local server",
                    "baseUrl": url,
                    "defaultModelId": models.first().map(|model| model.id.as_str()),
                    "protocol": "openai-chat",
                    "client": "openai-compatible",
                    "capabilities": ["tools", "streaming"],
                },
                "models": named(),
            }),
            Self::Continue => Value::Null,
        }
    }

    fn model(self, model: &LocalModel) -> Value {
        let (id, input, context) = (model.id.as_str(), model.input(), model.context);
        let output = MAX_OUTPUT.min(context / 2);
        match self {
            Self::OpenCode => json!({
                "name": id,
                "attachment": model.vision,
                "reasoning": true,
                "tool_call": true,
                "limit": { "context": context, "output": output },
                "modalities": { "input": input, "output": ["text"] },
            }),
            Self::Pi => json!({
                "id": id,
                "name": id,
                "reasoning": true,
                "input": input,
                "contextWindow": context,
                "maxTokens": output,
                "thinkingLevelMap": {
                    "off": "none",
                    "minimal": "low",
                    "low": "low",
                    "medium": "high",
                    "high": "high",
                    "xhigh": "xhigh",
                    "max": null,
                },
                "compat": { "maxTokensField": "max_tokens" },
            }),
            Self::Zed => json!({
                "name": id,
                "display_name": id,
                "max_tokens": context,
                "max_output_tokens": output,
                "capabilities": {
                    "tools": true,
                    "images": model.vision,
                    "parallel_tool_calls": false,
                    "prompt_cache_key": false,
                    "chat_completions": true,
                    "max_tokens_parameter": true,
                },
            }),
            Self::VsCode => json!({
                "id": id,
                "name": id,
                "url": model.v1(),
                "toolCalling": true,
                "vision": model.vision,
                "maxInputTokens": context - output,
                "maxOutputTokens": output,
            }),
            Self::Cline => {
                let mut abilities = vec!["tools", "streaming"];
                abilities.extend(model.vision.then_some("images"));
                json!({
                    "id": id,
                    "name": id,
                    "maxTokens": output,
                    "contextWindow": context,
                    "maxInputTokens": context - output,
                    "capabilities": abilities,
                    "supportsVision": model.vision,
                })
            }
            Self::Continue if model.embeds => json!({
                "name": format!("Local: {id}"),
                "version": "1.0.0",
                "schema": "v1",
                "models": [{
                    "name": format!("Local: {id}"),
                    "provider": "openai",
                    "model": id,
                    "apiBase": model.v1(),
                    "apiKey": KEY,
                    "roles": ["embed"],
                }],
            }),
            Self::Continue => {
                let mut abilities = vec!["tool_use"];
                abilities.extend(model.vision.then_some("image_input"));
                json!({
                    "name": format!("Local: {id}"),
                    "version": "1.0.0",
                    "schema": "v1",
                    "models": [{
                        "name": format!("Local: {id}"),
                        "provider": "openai",
                        "model": id,
                        "apiBase": model.v1(),
                        "apiKey": KEY,
                        "roles": ["chat", "edit", "apply"],
                        "capabilities": abilities,
                        "defaultCompletionOptions": {
                            "contextLength": context,
                            "maxTokens": output,
                        },
                    }],
                })
            }
        }
    }
}

/// How the names of the files start that this app has in Continue's folder.
const OWN: &str = "model-launcher";

/// Continue takes one model from each file. JSON is YAML too.
fn continue_changes(dir: &Path, models: &[LocalModel]) -> Result<Vec<(PathBuf, Option<String>)>> {
    let mut changes = Vec::new();
    let mut wanted = Vec::new();
    for (ix, model) in models.iter().enumerate() {
        let name = match ix {
            0 => format!("{OWN}.yaml"),
            _ => format!("{OWN}-{}.yaml", ix + 1),
        };
        let text = serde_json::to_string_pretty(&App::Continue.model(model))?;
        let path = dir.join(&name);
        if fs::read_to_string(&path).ok().as_deref() != Some(&text) {
            changes.push((path, Some(text)));
        }
        wanted.push(name);
    }
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let number = name
            .strip_prefix(OWN)
            .and_then(|rest| rest.strip_suffix(".yaml"));
        let is_own = number.is_some_and(|rest| {
            let digits = rest.strip_prefix('-').unwrap_or_default();
            !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
        });
        if is_own && !wanted.contains(&name) {
            changes.push((entry.path(), None));
        }
    }
    Ok(changes)
}

/// Set the `local` entry in the object at `path`, creating what is missing.
fn set_provider(root: &CstRootNode, path: &[&str], entry: Value) -> Result<bool> {
    let mut object: CstObject = root
        .object_value_or_create()
        .context("the file is not a JSON object")?;
    for key in path {
        object = object
            .object_value_or_create(key)
            .with_context(|| format!("\"{key}\" is not an object"))?;
    }
    match object.get(PROVIDER) {
        Some(prop) if prop.value().is_some_and(|now| is_same(&now, &entry)) => return Ok(false),
        Some(prop) => prop.set_value(to_input(entry)),
        None => {
            object.append(PROVIDER, to_input(entry));
        }
    }
    Ok(true)
}

/// VS Code keeps a list of providers, each with its name inside.
fn set_vs_code(root: &CstRootNode, mut entry: Value) -> Result<bool> {
    let Some(list) = root.array_value_or_create() else {
        bail!("the file is not a JSON list");
    };
    let existing = list.elements().into_iter().find_map(|node| {
        let value = node.to_serde_value()?;
        (value["name"] == entry["name"] && value["vendor"] == entry["vendor"])
            .then_some((node, value))
    });
    let Some((node, value)) = existing else {
        // Appending an object to a list indents its insides one level short;
        // replacing it does not.
        if let Some(object) = list.append(to_input(entry.clone())).as_object() {
            object.replace_with(to_input(entry));
        }
        return Ok(true);
    };
    // VS Code may move the key to its secret store and leave a reference.
    if let Some(key) = value.get("apiKey") {
        entry["apiKey"] = key.clone();
    }
    if value == entry {
        return Ok(false);
    }
    node.as_object()
        .context("the \"local\" provider is not an object")?
        .replace_with(to_input(entry));
    Ok(true)
}

fn is_same(node: &CstNode, entry: &Value) -> bool {
    node.to_serde_value().is_some_and(|now| now == *entry)
}

fn to_input(value: Value) -> CstInputValue {
    match value {
        Value::Null => CstInputValue::Null,
        Value::Bool(b) => CstInputValue::Bool(b),
        Value::Number(n) => CstInputValue::Number(n.to_string()),
        Value::String(s) => CstInputValue::String(s),
        Value::Array(items) => CstInputValue::Array(items.into_iter().map(to_input).collect()),
        Value::Object(props) => {
            CstInputValue::Object(props.into_iter().map(|(k, v)| (k, to_input(v))).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> LocalModel {
        LocalModel {
            id: "my-model".into(),
            port: 8081,
            context: 262_144,
            vision: true,
            embeds: false,
        }
    }

    fn parse(text: &str) -> Value {
        CstRootNode::parse(text, &ParseOptions::default())
            .unwrap()
            .to_serde_value()
            .unwrap()
    }

    #[test]
    fn everything_else_in_the_file_stays() {
        let before = "{\r\n  // my notes\r\n  \"theme\": \"dark\",\r\n  \"language_models\": {\r\n    \"openai_compatible\": {\r\n      \"basalt\": { \"api_url\": \"http://mine\", }, // keep\r\n    },\r\n  },\r\n}\r\n";
        let after = App::Zed.updated(before, &[model()]).unwrap().unwrap();
        for kept in [
            "  // my notes\r\n  \"theme\": \"dark\",\r\n",
            "\"basalt\": { \"api_url\": \"http://mine\", }, // keep\r\n",
        ] {
            assert!(after.contains(kept), "{after}");
        }
        assert!(!after.replace("\r\n", "").contains('\n'), "mixed line ends");
        let local = &parse(&after)["language_models"]["openai_compatible"]["local"];
        assert_eq!(local["api_url"], "http://127.0.0.1:8081/v1");
        assert_eq!(local["available_models"][0]["name"], "my-model");
    }

    #[test]
    fn a_second_update_changes_nothing_and_a_new_context_does() {
        // Continue has files of its own; see below.
        for app in App::ALL.into_iter().filter(|app| *app != App::Continue) {
            let empty = if app == App::VsCode { "[]" } else { "{}" };
            let first = app.updated(empty, &[model()]).unwrap().unwrap();
            assert_eq!(app.updated(&first, &[model()]).unwrap(), None, "{app:?}");

            let changed = LocalModel {
                id: "other".into(),
                port: 9000,
                context: 160_000,
                vision: false,
                embeds: false,
            };
            let second = app
                .updated(&first, std::slice::from_ref(&changed))
                .unwrap()
                .unwrap();
            assert!(second.contains(":9000/v1") && !second.contains(":8081"));
            assert!(second.contains("other") && !second.contains("my-model"));
            // back again gives the first file, so nothing piles up.
            assert_eq!(app.updated(&second, &[model()]).unwrap().unwrap(), first);
        }
    }

    #[test]
    fn vs_code_keeps_its_own_key_and_the_other_providers() {
        let before = r#"[
	{ "name": "local", "vendor": "customendpoint", "apiKey": "${input:secret}" },
	{ "name": "OpenRouter", "vendor": "openrouter" }
]"#;
        let after = App::VsCode.updated(before, &[model()]).unwrap().unwrap();
        let list = parse(&after);
        assert_eq!(list[0]["apiKey"], "${input:secret}");
        assert_eq!(list[0]["models"][0]["maxInputTokens"], 229_376);
        assert_eq!(list[1]["name"], "OpenRouter");
        assert_eq!(App::VsCode.updated(&after, &[model()]).unwrap(), None);
    }

    #[test]
    fn a_new_name_is_followed_where_the_model_is_picked() {
        let renamed = LocalModel {
            id: "new".into(),
            ..model()
        };
        let after = |app: App, text: &str| {
            let text = app.updated(text, &[model()]).unwrap().unwrap();
            parse(
                &app.updated(&text, std::slice::from_ref(&renamed))
                    .unwrap()
                    .unwrap(),
            )
        };
        let open_code = r#"{ "model": "local/my-model", "small_model": "local/mine" }"#;
        let after_open_code = after(App::OpenCode, open_code);
        assert_eq!(after_open_code["model"], "local/new");
        assert_eq!(after_open_code["small_model"], "local/mine");

        let zed = |provider: &str| {
            let text = json!({ "agent": { "default_model": { "provider": provider, "model": "my-model" } } });
            after(App::Zed, &text.to_string())["agent"]["default_model"]["model"].clone()
        };
        assert_eq!(
            (zed("local"), zed("other")),
            (json!("new"), json!("my-model"))
        );
    }

    #[test]
    fn a_file_of_another_shape_is_refused() {
        assert!(
            App::OpenCode
                .updated("{ \"provider\": 3 }", &[model()])
                .is_err()
        );
        assert!(App::Pi.updated("[1]", &[model()]).is_err());
        assert!(App::VsCode.updated("{}", &[model()]).is_err());
        assert!(App::Zed.updated("{ \"a\": ", &[model()]).is_err());
    }

    #[test]
    fn all_models_are_listed_and_the_first_is_the_usual_one() {
        let other = LocalModel {
            id: "small".into(),
            context: 8_192,
            ..model()
        };
        let models = [model(), other];
        let after = |app: App, empty: &str| parse(&app.updated(empty, &models).unwrap().unwrap());
        let open_code = after(App::OpenCode, "{}");
        let listed = &open_code["provider"]["local"]["models"];
        assert_eq!(listed["my-model"]["limit"]["output"], MAX_OUTPUT);
        assert_eq!(listed["small"]["limit"]["output"], 4_096);
        assert_eq!(after(App::VsCode, "[]")[0]["models"][1]["id"], "small");
        let cline = after(App::Cline, "{}");
        assert_eq!(cline["version"], 1);
        let local = &cline["providers"]["local"];
        assert_eq!(local["provider"]["defaultModelId"], "my-model");
        assert_eq!(local["models"]["small"]["contextWindow"], 8_192);
    }

    #[test]
    fn continue_gets_a_file_for_each_model_and_keeps_its_own() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "mine.yaml",
            "model-launcher-x.yaml",
            "model-launcher-2.yaml",
        ] {
            fs::write(dir.path().join(name), "old").unwrap();
        }
        let changes = |models: &[LocalModel]| continue_changes(dir.path(), models).unwrap();
        let one = changes(&[model()]);
        assert_eq!(one.len(), 2);
        let (path, text) = &one[0];
        let text = text.as_ref().unwrap();
        assert_eq!(parse(text)["models"].as_array().unwrap().len(), 1);
        assert!(one[1].0.ends_with("model-launcher-2.yaml") && one[1].1.is_none());
        fs::write(path, text).unwrap();
        fs::remove_file(&one[1].0).unwrap();
        assert!(changes(&[model()]).is_empty());
        assert_eq!(changes(&[model(), model()]).len(), 1);
        let search = LocalModel {
            embeds: true,
            ..model()
        };
        let both = changes(&[model(), search]);
        let text = parse(both[0].1.as_ref().unwrap());
        assert_eq!(text["models"][0]["roles"], json!(["embed"]));
    }
}
