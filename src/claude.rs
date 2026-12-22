//! Opens Claude Code on the local model, in a window of its own. Only that
//! window is told, so the user's own login and settings stay as they are.

use std::{
    os::windows::process::CommandExt as _,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context as _, Result, ensure};
use serde_json::{Map, Value, json};
use windows_sys::Win32::System::Threading::CREATE_NEW_CONSOLE;

use crate::{
    apps::{KEY, LocalModel, MAX_OUTPUT},
    files,
    launch::HOST,
};

/// These would send Claude Code elsewhere, whatever the address says.
const OTHER_WAYS: [&str; 11] = [
    "ANTHROPIC_API_KEY",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "ANTHROPIC_UNIX_SOCKET",
    "CLAUDE_CODE_USE_FOUNDRY",
    "ANTHROPIC_FOUNDRY_BASE_URL",
    "ANTHROPIC_FOUNDRY_RESOURCE",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_ANTHROPIC_AWS",
    "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
    "CLAUDE_CODE_USE_MANTLE",
];

/// Its program, from the `PATH` or where its installer puts it.
pub fn find() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain([files::home().join(".local").join("bin")])
        .flat_map(|dir| [dir.join("claude.exe"), dir.join("claude.cmd")])
        .find(|exe| exe.is_file())
}

/// Open it in the folder `dir`, on the model that is served.
pub fn open(dir: &Path, model: &LocalModel) -> Result<()> {
    ensure!(dir.is_dir(), "{} is not a folder", dir.display());
    let exe = find().context("Claude Code was not found on this computer")?;
    // The user's own settings can hold the same names, and only win over the
    // environment, not over a file that is given.
    let settings = files::local()
        .join("ModelLauncher")
        .join("claude-code.json");
    files::write_atomic(&settings, &serde_json::to_string_pretty(&overlay(model))?)?;
    let mut command = Command::new(exe);
    for name in OTHER_WAYS {
        command.env_remove(name);
    }
    command
        .envs(environment(model))
        .args(["--model", &model.id, "--settings"])
        .arg(settings)
        .current_dir(dir)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .context("start Claude Code")?;
    Ok(())
}

fn environment(model: &LocalModel) -> [(&'static str, String); 10] {
    let context = model.context.to_string();
    [
        (
            "ANTHROPIC_BASE_URL",
            format!("http://{HOST}:{}", model.port),
        ),
        ("ANTHROPIC_AUTH_TOKEN", KEY.into()),
        ("ANTHROPIC_MODEL", model.id.clone()),
        ("CLAUDE_CODE_SUBAGENT_MODEL", "inherit".into()),
        // It would otherwise take the model for one with 200,000 tokens.
        ("CLAUDE_CODE_MAX_CONTEXT_TOKENS", context.clone()),
        ("CLAUDE_CODE_AUTO_COMPACT_WINDOW", context),
        ("CLAUDE_AUTOCOMPACT_PCT_OVERRIDE", "90".into()),
        ("CLAUDE_CODE_MAX_OUTPUT_TOKENS", MAX_OUTPUT.to_string()),
        // It changes with every request, so nothing would be cached.
        ("CLAUDE_CODE_ATTRIBUTION_HEADER", "0".into()),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".into()),
    ]
}

fn overlay(model: &LocalModel) -> Value {
    let off = OTHER_WAYS.map(|name| (name.to_string(), json!("")));
    let on = environment(model).map(|(name, value)| (name.to_string(), json!(value)));
    let env: Map<String, Value> = off.into_iter().chain(on).collect();
    json!({ "env": env, "availableModels": [model.id] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_name_the_server_and_no_other_way() {
        let model = LocalModel {
            id: "my-model".into(),
            port: 8081,
            context: 160_000,
            vision: false,
            embeds: false,
        };
        let env = &overlay(&model)["env"];
        assert_eq!(env["ANTHROPIC_BASE_URL"], "http://127.0.0.1:8081");
        assert_eq!(env["CLAUDE_CODE_MAX_CONTEXT_TOKENS"], "160000");
        assert_eq!(env["ANTHROPIC_MODEL"], "my-model");
        assert_eq!(env["ANTHROPIC_API_KEY"], "");
    }
}
