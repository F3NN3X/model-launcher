//! "Start with Windows": a Run value of this user, which needs no rights.

use std::path::Path;

use windows_registry::{CURRENT_USER, Result};

use crate::files;

/// Start in the tray, without the window.
pub const HIDDEN: &str = "--hidden";

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Windows keeps what the user switched off in Task Manager.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

fn value() -> &'static str {
    if files::is_test_run() {
        "ModelLauncher.Test"
    } else {
        "ModelLauncher"
    }
}

fn command(exe: &Path) -> String {
    format!("\"{}\" {HIDDEN}", exe.display())
}

/// Whether Windows starts this very exe at sign-in.
pub fn enabled() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let runs = CURRENT_USER
        .open(RUN)
        .and_then(|key| key.get_string(value()))
        .is_ok_and(|now| now.eq_ignore_ascii_case(&command(&exe)));
    // an odd first byte marks an entry that is off.
    let switched_off = CURRENT_USER
        .open(APPROVED)
        .and_then(|key| key.get_value(value()))
        .is_ok_and(|flag| flag.first().is_some_and(|byte| byte & 1 == 1));
    runs && !switched_off
}

pub fn set(on: bool) -> Result<()> {
    let run = CURRENT_USER.create(RUN)?;
    if !on {
        return run.remove_value(value());
    }
    let exe = std::env::current_exe()?;
    // Switching it on here overrules an earlier "off" in Task Manager.
    if let Ok(key) = CURRENT_USER.create(APPROVED) {
        let _ = key.remove_value(value());
    }
    run.set_string(value(), command(&exe))
}
