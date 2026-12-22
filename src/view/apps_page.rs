//! The apps that use the model, and keeping them up to date with the server.

use std::path::PathBuf;

use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _, button::Button, clipboard::Clipboard, h_flex,
    input::Input, notification::Notification, switch::Switch, v_flex,
};
use gpui_kit::{
    AnyElement, Context, Div, IntoElement, ParentElement as _, SharedString, Styled as _, Window,
    div, px,
};

use super::Launcher;
use crate::{
    aider,
    apps::{App, LocalModel, State},
    claude,
    config::{self, Config},
    launch::Launch,
    server::Status,
    ui,
};

/// A tool that is told of the model when it is opened.
#[derive(Clone, Copy)]
enum Tool {
    Claude,
    Aider,
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Aider => "Aider",
        }
    }

    fn is_here(self) -> bool {
        match self {
            Self::Claude => claude::find().is_some(),
            Self::Aider => aider::find().is_some(),
        }
    }
}

impl Launcher {
    /// The model to open a tool on: of the selected preset if it runs, or else
    /// another one that does.
    fn ready_model(&self, cx: &gpui_kit::App) -> Option<LocalModel> {
        let running = self.servers.running(cx);
        let shown = self.shown_server().entity_id();
        let ready = running.iter().filter(|(server, _)| {
            matches!(server.read(cx).status(), Status::Ready | Status::Asleep)
        });
        let ready = ready.filter(|(_, launch)| !launch.model.embeds);
        let (_, launch) = ready.max_by_key(|(server, _)| server.entity_id() == shown)?;
        Some(launch.model.clone())
    }

    pub(super) fn selected_launch(&self) -> Launch {
        Launch::new(&self.config, self.config.preset())
    }

    /// Read the apps' settings again to show where they stand.
    pub(super) fn check_apps(&mut self, cx: &mut Context<Self>) {
        let models = self.local_models(None, cx);
        self.app_states = App::ALL.map(|app| app.state(&models));
        cx.notify();
    }

    /// Give every app that is switched on the `models`, and say what changed.
    pub(super) fn update_apps(
        &mut self,
        models: Vec<LocalModel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut changed = Vec::new();
        for app in App::ALL {
            if self.config.skipped_apps.contains(&app) {
                continue;
            }
            match app.update(&models) {
                Ok(true) => changed.push(app),
                Ok(false) => {}
                Err(err) => window.push_notification(
                    Notification::error(format!("{} was not updated: {err:#}", app.name())),
                    cx,
                ),
            }
        }
        if !changed.is_empty() {
            let note = updated_message(&changed, &models);
            window.push_notification(Notification::success(note), cx);
        }
    }

    /// Serve every model under the name in the field from now on. A running
    /// server has to start again for it, so that is asked first.
    pub(super) fn ask_new_model_id(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.fields.model_id.read(cx).value().trim().to_string();
        if id == self.config.model_id {
            return;
        }
        if !config::is_model_id(&id) {
            let note = "Use up to 64 letters, digits and . _ - : / in the model id, starting with a letter or digit";
            return window.push_notification(Notification::error(note), cx);
        }
        if self.main_server().read(cx).launch().is_none() {
            return self.use_model_id(id, window, cx);
        }
        let view = cx.entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (view, id) = (view.clone(), id.clone());
            alert
                .title(format!("Serve models as “{id}”?"))
                .description("The server is started again, which ends the requests under way. Then the apps are updated.")
                .show_cancel(true)
                .ok_text("Change and restart")
                .on_ok(move |_, window, cx| {
                    view.update(cx, |view, cx| view.use_model_id(id.clone(), window, cx));
                    true
                })
        });
    }

    fn use_model_id(&mut self, model_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let config = Config {
            model_id,
            ..self.config.clone()
        };
        self.set_config(config, cx);
        let running = self
            .main_server()
            .read(cx)
            .launch()
            .map(|l| l.preset.clone());
        match running {
            // Which also updates the apps.
            Some(name) => {
                let preset = self.config.presets.iter().find(|p| p.name == name);
                let preset = preset.unwrap_or(self.config.preset()).clone();
                self.start_preset(&preset, window, cx);
            }
            None => {
                self.update_apps(self.local_models(None, cx), window, cx);
                self.sync_on_demand(cx);
            }
        }
        self.check_apps(cx);
    }

    pub(super) fn apps_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let address = format!("http://{}:{}/v1", crate::launch::HOST, self.config.port);
        let copied = |id: &'static str, value: String| {
            h_flex()
                .gap(px(4.))
                .child(ui::description(value.clone()))
                .child(Clipboard::new(id).value(value).tooltip("Copy"))
        };
        let server =
            ui::card([
                ui::row(
                    "Model id",
                    Some(
                        "The name of whichever preset runs. One can have its own instead, under More settings"
                            .into(),
                    ),
                    h_flex()
                        .gap(px(8.))
                        .child(
                            div()
                                .w(px(200.))
                                .child(Input::new(&self.fields.model_id).aria_label("Model id")),
                        )
                        .child(
                            Button::new("use-model-id")
                                .label("Change")
                                .accessibility_label("Change the model id")
                                .outline()
                                .disabled(
                                    self.fields.model_id.read(cx).value().trim()
                                        == self.config.model_id,
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.ask_new_model_id(window, cx)
                                })),
                        )
                        .child(
                            Clipboard::new("copy-model-id")
                                .value(self.config.model_id.clone())
                                .tooltip("Copy"),
                        ),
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
                        let models = this.local_models(None, cx);
                        this.update_apps(models, window, cx);
                        this.check_apps(cx);
                    })),
            ))
            .child(ui::section("Server", None, server))
            .child(ui::section("Kept up to date", None, ui::card(rows)))
            .child(ui::section(
                "Open on the model",
                Some("In a window of its own; their settings stay as they are"),
                self.tools_card(cx),
            ))
            .child(ui::section("Follow by themselves", None, follow))
            .into_any_element()
    }

    /// Opening tools for the console on the model, without changing their settings.
    fn tools_card(&self, cx: &mut Context<Self>) -> Div {
        let model = self.ready_model(cx);
        let ready = model.is_some();
        let folder = self.config.claude_folder.as_ref();
        let folder = folder.filter(|dir| dir.is_dir());
        let rows = [Tool::Claude, Tool::Aider].map(|tool| {
            let (name, found) = (tool.name(), tool.is_here());
            let about: SharedString = match (&model, folder) {
                _ if !found => "Not found on this computer".into(),
                (None, _) => "Start the server to open it on the model".into(),
                (Some(model), Some(dir)) => {
                    format!("On {}. Last in {}", model.id, dir.display()).into()
                }
                (Some(model), None) => format!("On {}", model.id).into(),
            };
            let again = folder.cloned().map(|dir| {
                Button::new(("tool-again", tool as usize))
                    .label("Open")
                    .accessibility_label(format!("Open {name} in the last folder"))
                    .outline()
                    .small()
                    .disabled(!ready || !found)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_tool(tool, dir.clone(), window, cx)
                    }))
            });
            let pick = Button::new(("tool-pick", tool as usize))
                .label("Open in a folder…")
                .accessibility_label(format!("Open {name} in a folder"))
                .outline()
                .small()
                .disabled(!ready || !found)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.pick_folder(None, window, cx, move |this, dir, window, cx| {
                        this.open_tool(tool, dir, window, cx)
                    });
                }));
            let buttons = h_flex().gap(px(8.)).children(again).child(pick);
            ui::row(name, Some(about), buttons)
        });
        ui::card(rows)
    }

    fn open_tool(&mut self, tool: Tool, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(model) = self.ready_model(cx) else {
            return;
        };
        let opened = match tool {
            Tool::Claude => claude::open(&dir, &model),
            Tool::Aider => aider::open(&dir, &model),
        };
        if let Err(err) = opened {
            let note = format!("{} was not opened: {err:#}", tool.name());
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
            (State::NotFound, _) => "Not found on this computer".into(),
            (State::Unreadable(why), _) => format!("Cannot be updated: {why}").into(),
            (_, false) => "Left as it is".into(),
            (State::Outdated, true) => "Updated at the next start".into(),
            (State::Current, true) if app == App::Zed => {
                "Up to date. Zed asks for a key once; any text works".into()
            }
            (State::Current, true) if app == App::Cline => {
                "Up to date. Pick “Local server” as its provider once".into()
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

fn updated_message(changed: &[App], models: &[LocalModel]) -> String {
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
    let what = match models {
        [only] => only.id.clone(),
        several => format!("{} models", several.len()),
    };
    format!("Updated {names} for {what}{restart}.")
}
