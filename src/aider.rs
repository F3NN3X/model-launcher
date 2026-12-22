//! Opens Aider on a model that is served, in a window of its own. Everything it
//! has to know is given on its command line, so its settings stay as they are.

use std::{
    os::windows::process::CommandExt as _,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context as _, Result, ensure};
use serde_json::{Value, json};
use windows_sys::Win32::System::Threading::CREATE_NEW_CONSOLE;

use crate::{
    apps::{KEY, LocalModel, MAX_OUTPUT},
    files,
};

/// Its program, from the `PATH` or where its installers put it.
pub fn find() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain([files::home().join(".local").join("bin")])
        .map(|dir| dir.join("aider.exe"))
        .find(|exe| exe.is_file())
}

/// Open it in the folder `dir`.
pub fn open(dir: &Path, model: &LocalModel) -> Result<()> {
    ensure!(dir.is_dir(), "{} is not a folder", dir.display());
    let exe = find().context("Aider was not found on this computer")?;
    let about = files::local()
        .join("ModelLauncher")
        .join("aider-models.json");
    files::write_atomic(&about, &serde_json::to_string_pretty(&metadata(model))?)?;
    Command::new(exe)
        .args(args(model))
        .arg("--model-metadata-file")
        .arg(about)
        .current_dir(dir)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .context("start Aider")?;
    Ok(())
}

fn args(model: &LocalModel) -> [String; 7] {
    [
        "--model".into(),
        format!("openai/{}", model.id),
        "--openai-api-base".into(),
        model.v1(),
        "--openai-api-key".into(),
        KEY.into(),
        "--no-show-model-warnings".into(),
    ]
}

/// It would otherwise not know when a conversation gets too long.
fn metadata(model: &LocalModel) -> Value {
    json!({
        format!("openai/{}", model.id): {
            "max_input_tokens": model.context,
            "max_output_tokens": MAX_OUTPUT.min(model.context),
            "input_cost_per_token": 0,
            "output_cost_per_token": 0,
            "litellm_provider": "openai",
            "mode": "chat",
            "supports_vision": model.vision,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_told_the_server_the_name_and_the_context() {
        let model = LocalModel {
            id: "my-model".into(),
            port: 8081,
            context: 32_768,
            vision: false,
            embeds: false,
        };
        let line = args(&model).join(" ");
        assert!(line.contains("--model openai/my-model"));
        assert!(line.contains("--openai-api-base http://127.0.0.1:8081/v1"));
        assert_eq!(
            metadata(&model)["openai/my-model"]["max_input_tokens"],
            32_768
        );
    }
}
