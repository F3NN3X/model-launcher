//! The apps that use the model, and keeping them up to date with the server.

use std::path::PathBuf;

use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _, button::Button, clipboard::Clipboard, h_flex,
    notification::Notification, switch::Switch, v_flex,
};
use gpui_kit::{
    AnyElement, Context, Div, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
    div, px,
};

use super::Launcher;
use crate::{
    apps::{App, LocalModel, MODEL_ID, State},
    claude,
    config::Config,
    launch::Launch,
    server::Status,
    ui,
};

impl Launcher {
    /// The running server, or the one Start would run.
    fn served_model(&self, cx: &gpui_kit::App) -> LocalModel {
        self.server
            .read(cx)
            .launch()
            .map_or_else(|| self.selected_launch().model, |running| running.model)
    }

    pub(super) fn selected_launch(&self) -> Launch {
        Launch::new(&self.config, self.config.preset())
    }

    /// Read the apps' settings again to show where they stand.
    pub(super) fn check_apps(&mut self, cx: &mut Context<Self>) {
        let model = self.served_model(cx);
        self.app_states = App::ALL.map(|app| app.state(&model));
        cx.notify();
    }

    /// Point every app that is switched on at `model`, and say what changed.
    pub(super) fn update_apps(
        &mut self,
        model: LocalModel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut changed = Vec::new();
        for app in App::ALL {
            if self.config.skipped_apps.contains(&app) {
                continue;
            }
            match app.update(&model) {
                Ok(true) => changed.push(app),
                Ok(false) => {}
                Err(err) => window.push_notification(
                    Notification::error(format!("{} was not updated: {err:#}", app.name())),
                    cx,
                ),
            }
        }
        if !changed.is_empty() {
            window.push_notification(Notification::success(updated_message(&changed)), cx);
        }
    }

    pub(super) fn apps_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let model = self.served_model(cx);
        let address = format!("http://{}:{}/v1", crate::launch::HOST, model.port);
        let copied = |id: &'static str, value: String| {
            h_flex()
                .gap(px(4.))
                .child(ui::description(value.clone()))
                .child(Clipboard::new(id).value(value).tooltip("Copy"))
        };
        let server = ui::card([
            ui::row(
                "Model id",
                Some("The same for every preset, so apps never need another one".into()),
                copied("copy-model-id", MODEL_ID.into()),
            ),
            ui::row(
                "Address",
                Some("For any other app that takes an OpenAI-compatible server".into()),
                copied("copy-address", address),
            ),
        ]);

        let rows: Vec<_> = App::ALL
            .into_iter()
            .zip(&self.app_states)
            .map(|(app, state)| self.app_row(app, state, cx))
            .collect();
        let outdated = App::ALL.iter().zip(&self.app_states).any(|(app, state)| {
            *state == State::Outdated && !self.config.skipped_apps.contains(app)
        });
        let follow = ui::card([ui::row(
            "T3 Code, Orca, Paseo and OpenChamber",
            Some("Their local models come from OpenCode, pi or Claude Code".into()),
            div(),
        )]);

        v_flex()
            .gap(px(24.))
            .child(ui::page_header(
                "Apps",
                "Each gets a “local” provider, kept in step with the server at every start",
                Button::new("update-apps")
                    .label("Update now")
                    .outline()
                    .small()
                    .disabled(!outdated)
                    .on_click(cx.listener(|this, _, window, cx| {
                        let model = this.served_model(cx);
                        this.update_apps(model, window, cx);
                        this.check_apps(cx);
                    })),
            ))
            .child(ui::section("Server", None, server))
            .child(ui::section("Kept up to date", None, ui::card(rows)))
            .child(ui::section("Claude Code", None, self.claude_card(cx)))
            .child(ui::section("Follow by themselves", None, follow))
            .into_any_element()
    }

    /// Opening Claude Code on the model, without changing its settings.
    fn claude_card(&self, cx: &mut Context<Self>) -> Div {
        let found = claude::find().is_some();
        let ready = matches!(
            self.server.read(cx).status(),
            Status::Ready | Status::Asleep
        );
        let folder = self
            .config
            .claude_folder
            .as_ref()
            .filter(|dir| dir.is_dir());
        let about: SharedString = match folder {
            _ if !found => "Not found on this computer".into(),
            _ if !ready => "Start the server to open it on the model".into(),
            Some(dir) => format!(
                "Uses the model in that window only. Last in {}",
                dir.display()
            )
            .into(),
            None => "Uses the model in that window only; your own login stays as it is".into(),
        };
        let again =
            folder.cloned().map(|dir| {
                Button::new("claude-again")
                    .label("Open")
                    .accessibility_label("Open Claude Code in the last folder")
                    .outline()
                    .small()
                    .disabled(!ready || !found)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_claude(dir.clone(), window, cx)
                    }))
            });
        let pick = Button::new("claude-pick")
            .label("Open in a folder…")
            .accessibility_label("Open Claude Code in a folder")
            .outline()
            .small()
            .disabled(!ready || !found)
            .on_click(cx.listener(|this, _, window, cx| {
                this.pick_folder(None, window, cx, Self::open_claude);
            }));
        let buttons = h_flex().gap(px(8.)).children(again).child(pick);
        ui::card([ui::row("Claude Code", Some(about), buttons)])
    }

    fn open_claude(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(err) = claude::open(&dir, &self.served_model(cx)) {
            let note = format!("Claude Code was not opened: {err:#}");
            return window.push_notification(Notification::error(note), cx);
        }
        let config = Config {
            claude_folder: Some(dir),
            ..self.config.clone()
        };
        self.set_config(config, cx);
    }

    fn app_row(&self, app: App, state: &State, cx: &mut Context<Self>) -> AnyElement {
        let on = !self.config.skipped_apps.contains(&app);
        let about: SharedString = match (state, on) {
            (State::NotFound, _) => "No settings file found".into(),
            (State::Unreadable(why), _) => format!("Cannot be updated: {why}").into(),
            (_, false) => "Left as it is".into(),
            (State::Outdated, true) => "Updated at the next start".into(),
            (State::Current, true) if app == App::Zed => {
                "Up to date. Zed asks for a key once; any text works".into()
            }
            (State::Current, true) => "Up to date".into(),
        };
        ui::row(
            app.name(),
            Some(about),
            Switch::new(app.name())
                .accessibility_label(format!("Keep {} up to date", app.name()))
                .checked(on && *state != State::NotFound)
                .disabled(*state == State::NotFound)
                .on_change(cx.listener(move |this, on: &bool, _, cx| {
                    this.set_config(this.config.clone().with_app(app, *on), cx);
                })),
        )
    }
}

fn updated_message(changed: &[App]) -> String {
    let names: Vec<_> = changed.iter().map(|app| app.name()).collect();
    let names = match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.concat(),
    };
    // OpenCode reads its settings only when it starts, and T3 Code runs it.
    let restart = if changed.contains(&App::OpenCode) {
        ". Restart OpenCode and T3 Code if they are open"
    } else {
        ""
    };
    format!("Updated {names} for {MODEL_ID}{restart}.")
}
