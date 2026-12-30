//! Model Launcher: pick a preset and run a local model.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod advice;
mod aider;
mod apps;
mod bench;
mod claude;
mod config;
mod door;
mod engine;
mod engines;
mod family;
mod files;
mod fit;
mod gate;
mod gguf;
mod glyphs;
mod help;
mod hub;
mod instance;
mod jobs;
mod launch;
mod live;
mod monitor;
mod origins;
mod packs;
mod preset;
mod preset_file;
mod process;
mod relay;
mod remote;
mod report;
mod request;
mod secrets;
mod server;
mod startup;
mod strata;
mod system;
mod transfer;
mod tray;
mod trial;
mod tune;
mod ui;
mod updates;
mod usage;
mod view;
mod watch;

use gpui_kit::{App, QuitMode};
use instance::Wish;

/// Start the selected preset right away, also in a copy that already runs.
const START: &str = "--start";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|arg| arg == process::INTERRUPT) {
        let number = |ix: usize| args.get(ix).and_then(|arg| arg.parse().ok());
        std::process::exit(number(1).map_or(2, |pid| {
            process::send_interrupt(pid, number(2).unwrap_or(1))
        }));
    }
    let asked = |flag: &str| args.iter().any(|arg| arg == flag);
    let (start, hidden) = (asked(START), asked(startup::HIDDEN));
    if !instance::claim() {
        instance::ask_first(if start { Wish::Start } else { Wish::Show });
        return;
    }

    gpui_kit::application()
        .with_assets(glyphs::Glyphs)
        // It lives in the tray while the window is closed.
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            // Windows shows notifications only for an app it can name.
            cx.set_app_identity("F3NN3X.ModelLauncher", tray::APP_NAME);
            ui::apply_theme(false, cx);
            view::open(view::Opening { start, hidden }, cx);
        });
}
