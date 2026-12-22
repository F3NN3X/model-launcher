//! Newer versions of this app, from its releases on GitHub.

use std::{path::PathBuf, process::Command, time::Duration};

use anyhow::{Context as _, Result};

use crate::{
    engines, files, hub,
    transfer::{self, Control, End, Permanent, Wanted},
};

const REPOSITORY: &str = "F3NN3X/model-launcher";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const PAUSE: Duration = Duration::from_millis(500);

/// A newer version of the app.
#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub version: String,
    /// The web page that tells what is new.
    pub notes: String,
    /// For a copy that was installed; others are replaced by hand.
    pub installer: Option<Wanted>,
}

/// `None` if this is the newest.
pub fn look() -> Result<Option<Update>> {
    let answer = match engines::ask(REPOSITORY) {
        Err(err) if is_gone(&err) => return Ok(None),
        answer => answer?,
    };
    let version = answer.tag_name.trim_start_matches('v').to_string();
    if !is_newer(&version, VERSION) {
        return Ok(None);
    }
    let installer = answer
        .assets
        .into_iter()
        .find(|asset| asset.name.ends_with("-setup.exe"))
        .filter(|_| is_installed());
    Ok(Some(Update {
        version,
        notes: answer.html_url,
        installer: installer.map(engines::Asset::wanted).transpose()?,
    }))
}

/// Nothing was released yet.
fn is_gone(err: &anyhow::Error) -> bool {
    err.downcast_ref::<Permanent>()
        .is_some_and(|why| why.0 == hub::GONE)
}

/// Whether the installer put this copy here: it leaves its uninstaller beside.
fn is_installed() -> bool {
    std::env::current_exe().is_ok_and(|exe| exe.with_file_name("unins000.exe").is_file())
}

/// Download the installer and check it.
pub fn download(installer: &Wanted) -> Result<PathBuf> {
    let dir = files::local().join("ModelLauncher").join("updates");
    let file = dir.join(&installer.file);
    // One from before is not trusted to be whole.
    transfer::remove(&file)?;
    let open = |file: &Wanted, from| hub::open_url(&file.path, from);
    let end = transfer::download(installer, &dir, &Control::default(), open, PAUSE)?;
    anyhow::ensure!(end == End::Finished, "The download was stopped");
    Ok(file)
}

/// Run the installer. It waits for this app to end, and starts the new one.
pub fn install(installer: &PathBuf) -> Result<()> {
    Command::new(installer)
        .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
        .spawn()
        .map(drop)
        .context("start the installer")
}

/// Whether `version` comes after `now`, by their numbers.
fn is_newer(version: &str, now: &str) -> bool {
    let numbers = |version: &str| -> Option<Vec<u32>> {
        version.split('.').map(|part| part.parse().ok()).collect()
    };
    // A name that is not a plain version, such as a test release, never is.
    numbers(version) > numbers(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_by_number() {
        assert!(is_newer("0.10.0", "0.9.9") && is_newer("1.0.0", "0.9.9"));
        assert!(!is_newer("0.1.0", "0.1.0") && !is_newer("0.0.9", "0.1.0"));
        assert!(!is_newer("0.2.0-beta", "0.1.0") && !is_newer("", "0.1.0"));
    }
}
