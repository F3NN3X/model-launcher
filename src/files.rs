//! Where files live, and writing them safely.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result};

/// In debug builds, a folder that stands in for the user's own, so a test run
/// touches neither this app's settings nor those of other apps.
fn stand_in(sub: &str) -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let root = std::env::var_os("MODEL_LAUNCHER_HOME")?;
    Some(PathBuf::from(root).join(sub))
}

pub fn is_test_run() -> bool {
    stand_in("").is_some()
}

pub fn home() -> PathBuf {
    stand_in("")
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir)
}

/// `%APPDATA%`
pub fn roaming() -> PathBuf {
    stand_in("AppData/Roaming")
        .or_else(dirs::config_dir)
        .unwrap_or_else(std::env::temp_dir)
}

/// `%LOCALAPPDATA%`
pub fn local() -> PathBuf {
    stand_in("AppData/Local")
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(std::env::temp_dir)
}

/// Replace the file in one step, so a crash never leaves half of it. A link is
/// followed, not replaced.
pub fn write_atomic(path: &Path, text: &str) -> Result<()> {
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.into());
    let dir = path.parent().context("the path has no folder")?;
    fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    let temp = path.with_extension("model-launcher.tmp");
    fs::write(&temp, text).with_context(|| format!("write {}", temp.display()))?;
    fs::rename(&temp, &path).with_context(|| format!("write {}", path.display()))
}
