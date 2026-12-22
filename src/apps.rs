//! Keeps other apps pointed at the server.
//!
//! Every model is served under one name, so an app needs one entry, a provider
//! called `local`. This app owns that entry and rewrites it when the port,
//! the context or vision changes; everything else in the file, comments
//! included, stays as it was.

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

/// The model id every preset is served as.
pub const MODEL_ID: &str = "qwen-local";
const MODEL_NAME: &str = "Qwen local";
const PROVIDER: &str = "local";
/// Basalt takes any key, but the apps want one that is not empty.
pub const KEY: &str = "local";
/// Kept free for the answer; the limit the apps' older local entries use.
pub const MAX_OUTPUT: u32 = 32_768;

/// What an app has to know about the server.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalModel {
    pub port: u16,
    pub context: u32,
    pub vision: bool,
}

impl LocalModel {
    fn v1(&self) -> String {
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
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Its settings file does not exist.
    NotFound,
    Current,
    Outdated,
    Unreadable(String),
}

impl App {
    pub const ALL: [Self; 4] = [Self::OpenCode, Self::Pi, Self::Zed, Self::VsCode];

    pub fn name(self) -> &'static str {
        match self {
            Self::OpenCode => "OpenCode",
            Self::Pi => "pi",
            Self::Zed => "Zed",
            Self::VsCode => "VS Code",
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
        }
    }

    pub fn state(self, model: &LocalModel) -> State {
        let path = self.path();
        if !path.exists() {
            return State::NotFound;
        }
        match self.pending(&path, model) {
            Ok(None) => State::Current,
            Ok(Some(_)) => State::Outdated,
            Err(err) => State::Unreadable(format!("{err:#}")),
        }
    }

    /// Bring the app's entry up to date; whether that changed its file. An app
    /// without a settings file is left alone.
    pub fn update(self, model: &LocalModel) -> Result<bool> {
        let path = self.path();
        if !path.exists() {
            return Ok(false);
        }
        let Some(text) = self.pending(&path, model)? else {
            return Ok(false);
        };
        // The file as it was before this app first touched it.
        let backup = path.with_extension("json.before-model-launcher");
        if !backup.exists() {
            fs::copy(&path, &backup).with_context(|| format!("back up {}", path.display()))?;
        }
        files::write_atomic(&path, &text)?;
        Ok(true)
    }

    /// The file's new text, or `None` if it is right already.
    fn pending(self, path: &Path, model: &LocalModel) -> Result<Option<String>> {
        let text = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        self.updated(&text, model)
            .with_context(|| format!("read {}", path.display()))
    }

    fn updated(self, text: &str, model: &LocalModel) -> Result<Option<String>> {
        let root = CstRootNode::parse(text, &ParseOptions::default())?;
        let entry = self.entry(model);
        let changed = match self {
            Self::OpenCode => set_provider(&root, &["provider"], entry)?,
            Self::Pi => set_provider(&root, &["providers"], entry)?,
            Self::Zed => set_provider(&root, &["language_models", "openai_compatible"], entry)?,
            Self::VsCode => set_vs_code(&root, entry)?,
        };
        Ok(changed.then(|| root.to_string()))
    }

    fn entry(self, model: &LocalModel) -> Value {
        let (url, input, context) = (model.v1(), model.input(), model.context);
        match self {
            Self::OpenCode => json!({
                "npm": "@ai-sdk/openai-compatible",
                "name": "Local server",
                "options": { "baseURL": url, "apiKey": KEY },
                "models": {
                    MODEL_ID: {
                        "name": MODEL_NAME,
                        "attachment": model.vision,
                        "reasoning": true,
                        "tool_call": true,
                        "limit": { "context": context, "output": MAX_OUTPUT },
                        "modalities": { "input": input, "output": ["text"] },
                    },
                },
            }),
            Self::Pi => json!({
                "baseUrl": url,
                "api": "openai-completions",
                "apiKey": KEY,
                "compat": { "supportsDeveloperRole": false },
                "models": [{
                    "id": MODEL_ID,
                    "name": MODEL_NAME,
                    "reasoning": true,
                    "input": input,
                    "contextWindow": context,
                    "maxTokens": MAX_OUTPUT,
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
                }],
            }),
            Self::Zed => json!({
                "api_url": url,
                "available_models": [{
                    "name": MODEL_ID,
                    "display_name": MODEL_NAME,
                    "max_tokens": context,
                    "max_output_tokens": MAX_OUTPUT,
                    "capabilities": {
                        "tools": true,
                        "images": model.vision,
                        "parallel_tool_calls": false,
                        "prompt_cache_key": false,
                        "chat_completions": true,
                        "max_tokens_parameter": true,
                    },
                }],
            }),
            Self::VsCode => json!({
                "name": PROVIDER,
                "vendor": "customendpoint",
                "apiKey": KEY,
                "apiType": "chat-completions",
                "models": [{
                    "id": MODEL_ID,
                    "name": MODEL_NAME,
                    "url": url,
                    "toolCalling": true,
                    "vision": model.vision,
                    "maxInputTokens": context.saturating_sub(MAX_OUTPUT),
                    "maxOutputTokens": MAX_OUTPUT,
                }],
            }),
        }
    }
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

    const MODEL: LocalModel = LocalModel {
        port: 8081,
        context: 262_144,
        vision: true,
    };

    fn parse(text: &str) -> Value {
        CstRootNode::parse(text, &ParseOptions::default())
            .unwrap()
            .to_serde_value()
            .unwrap()
    }

    #[test]
    fn everything_else_in_the_file_stays() {
        let before = "{\r\n  // my notes\r\n  \"theme\": \"dark\",\r\n  \"language_models\": {\r\n    \"openai_compatible\": {\r\n      \"basalt\": { \"api_url\": \"http://mine\", }, // keep\r\n    },\r\n  },\r\n}\r\n";
        let after = App::Zed.updated(before, &MODEL).unwrap().unwrap();
        for kept in [
            "  // my notes\r\n  \"theme\": \"dark\",\r\n",
            "\"basalt\": { \"api_url\": \"http://mine\", }, // keep\r\n",
        ] {
            assert!(after.contains(kept), "{after}");
        }
        assert!(!after.replace("\r\n", "").contains('\n'), "mixed line ends");
        let local = &parse(&after)["language_models"]["openai_compatible"]["local"];
        assert_eq!(local["api_url"], "http://127.0.0.1:8081/v1");
        assert_eq!(local["available_models"][0]["name"], MODEL_ID);
    }

    #[test]
    fn a_second_update_changes_nothing_and_a_new_context_does() {
        for app in App::ALL {
            let empty = if app == App::VsCode { "[]" } else { "{}" };
            let first = app.updated(empty, &MODEL).unwrap().unwrap();
            assert_eq!(app.updated(&first, &MODEL).unwrap(), None, "{app:?}");

            let changed = LocalModel {
                port: 9000,
                context: 160_000,
                vision: false,
            };
            let second = app.updated(&first, &changed).unwrap().unwrap();
            assert!(second.contains(":9000/v1") && !second.contains(":8081"));
            assert_eq!(second.matches(MODEL_ID).count(), 1, "{second}");
            // back again gives the first file, so nothing piles up.
            assert_eq!(app.updated(&second, &MODEL).unwrap().unwrap(), first);
        }
    }

    #[test]
    fn vs_code_keeps_its_own_key_and_the_other_providers() {
        let before = r#"[
	{ "name": "local", "vendor": "customendpoint", "apiKey": "${input:secret}" },
	{ "name": "OpenRouter", "vendor": "openrouter" }
]"#;
        let after = App::VsCode.updated(before, &MODEL).unwrap().unwrap();
        let list = parse(&after);
        assert_eq!(list[0]["apiKey"], "${input:secret}");
        assert_eq!(list[0]["models"][0]["maxInputTokens"], 229_376);
        assert_eq!(list[1]["name"], "OpenRouter");
        assert_eq!(App::VsCode.updated(&after, &MODEL).unwrap(), None);
    }

    #[test]
    fn a_file_of_another_shape_is_refused() {
        assert!(
            App::OpenCode
                .updated("{ \"provider\": 3 }", &MODEL)
                .is_err()
        );
        assert!(App::Pi.updated("[1]", &MODEL).is_err());
        assert!(App::VsCode.updated("{}", &MODEL).is_err());
        assert!(App::Zed.updated("{ \"a\": ", &MODEL).is_err());
    }
}
