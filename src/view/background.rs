//! Life without the window: the tray, later copies of the app, and telling the
//! user what happens while they are elsewhere.

use gpui_kit::component::{
    TitleBar, WindowExt as _, button::ButtonVariant, notification::Notification,
};
use gpui_kit::{
    App, AppContext as _, Bounds, Context, Entity, SharedString, SystemNotification, Window,
    WindowBounds, WindowOptions, px, size,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{IsIconic, SW_HIDE, SW_RESTORE, SW_SHOW, ShowWindowAsync},
};

use super::{Launcher, Page};
use crate::{
    config::Config,
    instance::{self, Wish},
    monitor::Monitor,
    server::{Server, Status},
    tray::{self, Action, Shown},
};

/// How the app was started.
#[derive(Clone, Copy)]
pub struct Opening {
    /// Start the selected preset.
    pub start: bool,
    /// Stay in the tray.
    pub hidden: bool,
}

pub fn open(opening: Opening, cx: &mut App) {
    let (actions, asked) = async_channel::unbounded();
    let has_tray = match tray::install(actions.clone(), cx) {
        Ok(()) => true,
        Err(err) => {
            eprintln!("no tray icon: {err:#}");
            false
        }
    };
    cx.on_system_notification_response({
        let actions = actions.clone();
        move |_, _| {
            let _ = actions.try_send(Action::Open);
        }
    });
    let (wishes, wished) = async_channel::unbounded();
    instance::listen(wishes);

    // Without a tray icon there would be no way to a hidden window.
    let visible = !(opening.hidden && has_tray);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1000.), px(820.)),
            cx,
        ))),
        window_min_size: Some(size(px(780.), px(520.))),
        show: visible,
        focus: visible,
        ..TitleBar::window_options()
    };
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        window.set_window_title(tray::APP_NAME);
        let view = cx.new(|cx| Launcher::new(window, cx));
        window.on_window_should_close(cx, {
            let view = view.clone();
            move |window, cx| view.update(cx, |view, cx| view.may_close(window, cx))
        });
        view
    });
    cx.spawn(async move |cx| {
        let (window, view) = match opened.await {
            Ok(opened) => opened,
            Err(err) => {
                eprintln!("the window did not open: {err:#}");
                return cx.update(|cx| cx.quit());
            }
        };
        cx.spawn(async move |_| {
            while let Ok(wish) = wished.recv().await {
                let action = match wish {
                    Wish::Show => Action::Open,
                    Wish::Start => Action::Start,
                };
                let _ = actions.try_send(action);
            }
        })
        .detach();
        let act = |action: Option<Action>, cx: &mut App| {
            window.update(cx, |_, window, cx| {
                view.update(cx, |view, cx| match action {
                    Some(action) => view.act(action, window, cx),
                    None if opening.start || view.config.start_server => {
                        view.start(window, cx);
                    }
                    None => {}
                })
            })
        };
        let _ = cx.update(|cx| act(None, cx));
        while let Ok(action) = asked.recv().await {
            if cx.update(|cx| act(Some(action), cx)).is_err() {
                return;
            }
        }
    })
    .detach();
}

impl Launcher {
    fn act(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            Action::Open => bring_back(window),
            Action::Live => self.show_live(cx),
            Action::Start if !self.servers.any_runs(cx) => {
                self.start(window, cx);
            }
            Action::Start => {}
            Action::Stop => self.stop_all_by_hand(cx),
            Action::Run(ix) => {
                self.select(ix, window, cx);
                let running = self.shown_server().read(cx).launch();
                if running.is_none_or(|running| !running.same_server(&self.selected_launch())) {
                    self.start(window, cx);
                }
            }
            Action::Quit => self.quit(cx),
        }
    }

    /// Closing the window leaves the app and its server running in the tray.
    /// Always false with a tray icon: the window is hidden, not closed.
    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !tray::is_installed(cx) {
            return self.may_quit(window, cx);
        }
        show_window(window, SW_HIDE);
        if !self.config.knows_tray {
            notify(
                "tray",
                "Model Launcher is still running",
                "Find it in the tray, where you can also quit it.",
                cx,
            );
            let config = Config {
                knows_tray: true,
                ..self.config.clone()
            };
            self.set_config(config, cx);
        }
        false
    }

    pub(super) fn on_server_change(
        &mut self,
        server: Entity<Server>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let status = server.read(cx).status().clone();
        self.quit_if_done(cx);
        let id = server.entity_id();
        if self.servers.seen.get(&id).unwrap_or(&Status::Stopped) != &status {
            // The window shows it by itself.
            if let Status::Failed(why) = &status
                && !window.is_window_active()
            {
                notify("server", "The server is not running", why.clone(), cx);
            }
            if status == Status::Stopped {
                self.on_demand.memory_freed();
            }
            self.servers.seen.insert(id, status.clone());
            self.update_tray(cx);
            self.sync_on_demand(cx);
            self.sync_sharing(cx);
            self.usage.save();
            if self.page == Page::Apps {
                self.check_apps(cx);
            }
            if status == Status::Ready {
                self.end_guide(cx);
            }
            self.go_on_with_test(window, cx);
        }
        self.count_usage(&server, cx);
        if let Some(why) = server.update(cx, |server, _| server.take_crash()) {
            let what = "The server ended and is starting again";
            if window.is_window_active() {
                let note = Notification::warning(format!("{what}. {why}"));
                window.push_notification(note, cx);
            } else {
                notify("server", what, why, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn on_memory_change(
        &mut self,
        monitor: Entity<Monitor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.adapt_presets(window, cx);
        // Only now is it known which engine suits the card.
        if self.page == Page::Guide && self.is_hub_new() {
            self.prepare_guide(cx);
        }
        let memory = monitor.read(cx).memory();
        if self.servers.any_runs(cx) && self.low_ram.check(memory) {
            let free = memory.free_ram.unwrap_or_default();
            let what = format!("Only {free:.1} GiB of RAM is free");
            let advice = "Close some apps, or requests to the model may be ended.";
            if window.is_window_active() {
                let note = Notification::warning(format!("{what}. {advice}"));
                window.push_notification(note, cx);
            } else {
                notify("ram", what, advice, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn update_tray(&self, cx: &mut Context<Self>) {
        let running = self.servers.running(cx);
        let is_stopping =
            |(server, _): &(Entity<Server>, _)| *server.read(cx).status() == Status::Stopping;
        let shown = Shown {
            status: self.headline(cx),
            running: !running.is_empty(),
            stopping: running.iter().any(is_stopping),
            presets: self
                .config
                .presets
                .iter()
                .map(|p| {
                    (
                        p.name.clone(),
                        running.iter().any(|(_, r)| r.preset == p.name),
                    )
                })
                .collect(),
        };
        tray::show(shown, cx);
    }

    /// Without a tray icon, closing ends the servers, so ask first. While they are
    /// already stopping, a second close does not wait for them.
    fn may_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.servers.any_runs(cx) || self.servers.quitting {
            cx.quit();
            return true;
        }
        if window.has_active_dialog(cx) {
            return false;
        }
        let view = cx.entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let view = view.clone();
            alert
                .title("Stop the server and quit?")
                .description("Apps using the model lose their connection.")
                .show_cancel(true)
                .ok_text("Stop and quit")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, _, cx| {
                    view.update(cx, |view, cx| view.quit(cx));
                    true
                })
        });
        false
    }
}

/// A Windows notification; a click on it opens the window.
pub(super) fn notify(
    tag: &'static str,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    cx: &App,
) {
    cx.show_system_notification(SystemNotification {
        tag: tag.into(),
        title: title.into(),
        body: body.into(),
        actions: Vec::new(),
    });
}

fn hwnd(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

fn show_window(window: &Window, how: i32) {
    if let Some(hwnd) = hwnd(window) {
        // SAFETY: a live window; the change is only queued, so gpui's window
        // procedure is not entered while the app is borrowed.
        unsafe { ShowWindowAsync(hwnd, how) };
    }
}

fn bring_back(window: &Window) {
    // SAFETY: a plain question about a live window.
    let minimized = hwnd(window).is_some_and(|hwnd| unsafe { IsIconic(hwnd) } != 0);
    show_window(window, if minimized { SW_RESTORE } else { SW_SHOW });
    window.activate_window();
}
