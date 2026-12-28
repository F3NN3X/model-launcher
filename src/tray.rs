//! The tray icon, which keeps the app at hand while its window is hidden.

use std::sync::Arc;

use async_channel::Sender;
use gpui_kit::{App, Global};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
};

pub const APP_NAME: &str = "Model Launcher";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open,
    /// Open the live window.
    Live,
    Start,
    Stop,
    /// Run the preset at this index, in place of a running one.
    Run(usize),
    Quit,
}

const OPEN: &str = "open";
const LIVE: &str = "live";
const START: &str = "start";
const STOP: &str = "stop";
const RUN: &str = "run:";
const QUIT: &str = "quit";

impl Action {
    fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            OPEN => Self::Open,
            LIVE => Self::Live,
            START => Self::Start,
            STOP => Self::Stop,
            QUIT => Self::Quit,
            _ => Self::Run(id.strip_prefix(RUN)?.parse().ok()?),
        })
    }
}

/// What the icon and its menu show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shown {
    /// In words, such as "Running Shockem".
    pub status: String,
    pub running: bool,
    pub stopping: bool,
    /// Every preset's name, and whether it is the running one.
    pub presets: Vec<(String, bool)>,
}

struct Tray {
    icon: TrayIcon,
    shown: Shown,
}

impl Global for Tray {}

/// Put the icon in the tray. It must be made on gpui's main thread, whose
/// message loop also serves the icon's own window.
pub fn install(actions: Sender<Action>, cx: &mut App) -> anyhow::Result<()> {
    let icon = TrayIconBuilder::new()
        // the app's own icon, embedded by build.rs.
        .with_icon(Icon::from_resource(1, None)?)
        .with_tooltip(APP_NAME)
        .with_menu_on_left_click(false)
        .build()?;
    let menu_actions = actions.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        if let Some(action) = Action::from_id(&event.id.0) {
            let _ = menu_actions.try_send(action);
        }
    })));
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            let _ = actions.try_send(Action::Open);
        }
    }));
    cx.set_global(Tray {
        icon,
        shown: Shown::default(),
    });
    Ok(())
}

/// Whether there is an icon to bring a hidden window back with.
pub fn is_installed(cx: &App) -> bool {
    cx.has_global::<Tray>()
}

pub fn show(shown: Shown, cx: &mut App) {
    if !is_installed(cx) || cx.global::<Tray>().shown == shown {
        return;
    }
    let tray = cx.global_mut::<Tray>();
    if let Ok(menu) = menu(&shown) {
        tray.icon.set_menu(Some(Box::new(menu)));
    }
    let _ = tray
        .icon
        .set_tooltip(Some(format!("{APP_NAME}\n{}", shown.status)));
    tray.shown = shown;
}

fn menu(shown: &Shown) -> tray_icon::menu::Result<Menu> {
    let presets = Submenu::new("Run preset", !shown.stopping);
    for (ix, (name, running)) in shown.presets.iter().enumerate() {
        // `&` marks a shortcut letter in menus.
        let name = name.replace('&', "&&");
        let id = format!("{RUN}{ix}");
        presets.append(&CheckMenuItem::with_id(id, name, true, *running, None))?;
    }
    let toggle = if shown.running {
        MenuItem::with_id(STOP, "Stop server", !shown.stopping, None)
    } else {
        MenuItem::with_id(START, "Start server", true, None)
    };
    Menu::with_items(&[
        &MenuItem::with_id(OPEN, format!("Open {APP_NAME}"), true, None),
        &MenuItem::with_id(LIVE, "Live window", true, None),
        &PredefinedMenuItem::separator(),
        &toggle,
        &presets,
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id(QUIT, "Quit", true, None),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_ids_become_actions() {
        assert_eq!(Action::from_id("run:12"), Some(Action::Run(12)));
        assert_eq!(Action::from_id(STOP), Some(Action::Stop));
        assert_eq!(Action::from_id("run:x"), None);
    }
}
