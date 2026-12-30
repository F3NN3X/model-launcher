//! Settings shared by every preset.

use std::path::PathBuf;

use gpui_kit::component::{
    WindowExt as _,
    button::Button,
    h_flex,
    input::{Input, InputState, NumberInput},
    notification::Notification,
    select::Select,
    switch::Switch,
    v_flex,
};
use gpui_kit::{
    AnyElement, Context, Div, Entity, IntoElement, ParentElement as _, PathPromptOptions,
    SharedString, Styled as _, Window, div, px,
};

use super::{Launcher, form::Options};
use crate::{config::Config, engine::Engine, packs::Pack, startup, ui};

/// The settings by what they are about.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Tab {
    #[default]
    General,
    Server,
    Downloads,
}

impl Launcher {
    pub(super) fn settings_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let f = &self.fields;
        let port = ui::row(
            "Port",
            Some("Apps kept up to date follow it at the next start".into()),
            div()
                .w(px(140.))
                .child(NumberInput::new(&f.port).accessibility_label("Port")),
        );
        let awake = ui::row(
            "Keep the PC awake while a model answers",
            Some("Up to five minutes longer. The screen may still go off".into()),
            Switch::new("keep-awake")
                .accessibility_label("Keep the PC awake while a model answers")
                .checked(self.config.keep_awake)
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    let config = Config {
                        keep_awake: *on,
                        ..this.config.clone()
                    };
                    this.set_config(config, cx);
                })),
        );
        let server = ui::card(
            std::iter::once(port)
                .chain(self.on_demand_rows(cx))
                .chain([awake])
                .chain(self.sharing_rows(cx)),
        );
        let list = |state: &Entity<Options>, label: &'static str| {
            div()
                .w(px(180.))
                .child(Select::new(state).accessibility_label(label))
        };
        let downloads = ui::card([
            ui::row(
                "Downloads at the same time",
                Some("Others wait for their turn".into()),
                list(&f.downloads_at_once, "Downloads at the same time"),
            ),
            ui::row(
                "Speed limit",
                Some("For all downloads together; 0 for none".into()),
                div().w(px(180.)).child(
                    NumberInput::new(&f.download_limit)
                        .accessibility_label("Speed limit, MB/s")
                        .suffix("MB/s"),
                ),
            ),
        ]);
        let app = ui::card([
            self.app_version_row(cx),
            ui::row("Look", None, list(&f.theme, "Look")),
            ui::row(
                "Start with Windows",
                Some("In the tray, without this window".into()),
                Switch::new("startup")
                    .accessibility_label("Start with Windows")
                    .checked(self.starts_with_windows)
                    .on_change(cx.listener(|this, on: &bool, window, cx| {
                        if let Err(err) = startup::set(*on) {
                            let note = format!("Start with Windows was not changed: {err}");
                            window.push_notification(Notification::error(note), cx);
                        }
                        this.starts_with_windows = startup::enabled();
                        cx.notify();
                    })),
            ),
            ui::row(
                "Start the server with the app",
                Some("Runs the preset selected last".into()),
                Switch::new("start-server")
                    .accessibility_label("Start the server with the app")
                    .checked(self.config.start_server)
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        let config = Config {
                            start_server: *on,
                            ..this.config.clone()
                        };
                        this.set_config(config, cx);
                    })),
            ),
            ui::row(
                "Get started",
                Some("The first steps: an engine, a model and a preset".into()),
                Button::new("open-guide")
                    .label("Open")
                    .accessibility_label("Open the first steps")
                    .outline()
                    .on_click(cx.listener(|this, _, _, cx| this.open_guide(cx))),
            ),
            ui::row(
                "Report for a problem",
                Some("Versions, card, preset and the end of the log, without keys or your name. Look it over before you post it".into()),
                self.report_button("report-from-settings", cx),
            ),
        ]);
        let tabs = [
            (Tab::General, "tab-general", "General"),
            (Tab::Server, "tab-server", "Server"),
            (Tab::Downloads, "tab-downloads", "Downloads"),
        ];
        let tabs = tabs.map(|(tab, id, label)| {
            ui::tab(id, label, tab == self.settings_tab).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.settings_tab = tab;
                    cx.notify();
                },
            ))
        });
        let page = v_flex()
            .gap(px(24.))
            .child(ui::page_header(
                "Settings",
                "Changes are saved as you make them",
                div(),
            ))
            .child(h_flex().gap(px(4.)).children(tabs));
        match self.settings_tab {
            Tab::General => page.child(app).child(self.preset_files_card(cx)),
            Tab::Server => page.child(server),
            Tab::Downloads => {
                page.child(downloads)
                    .child(ui::section("Hugging Face", None, self.token_card(cx)))
            }
        }
        .into_any_element()
    }

    /// The folders of engines that the user has unpacked.
    pub(super) fn own_engines_card(&self, cx: &mut Context<Self>) -> Div {
        let f = &self.fields;
        let folder = |id: &'static str, label: &'static str, input: &Entity<InputState>| {
            let state = input.clone();
            h_flex()
                .gap(px(8.))
                .child(div().w(px(280.)).child(Input::new(input).aria_label(label)))
                .child(
                    Button::new(id)
                        .label("Browse…")
                        .accessibility_label(format!("Browse for the {label}"))
                        .outline()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.browse(state.clone(), window, cx)
                        })),
                )
        };
        let found = |engine: Engine| -> SharedString {
            match self.models_in_own_folder(engine) {
                0 => format!("No .{} files found here", engine.extension()).into(),
                1 => "1 model found".into(),
                n => format!("{n} models found").into(),
            }
        };
        let one_folder = self.config.models_folder.is_some();
        let release = |engine: Engine| -> SharedString {
            if one_folder {
                return "The unpacked release".into();
            }
            match self.models_in_own_folder(engine) {
                0 => "No models found in its models folder".into(),
                1 => "1 model found in its models folder".into(),
                n => format!("{n} models found in its models folder").into(),
            }
        };
        let rows = [
            Some(ui::row(
                "Basalt",
                Some("The unpacked release".into()),
                folder("browse-basalt", "Basalt folder", &f.basalt_dir),
            )),
            // Not used with one folder for all models.
            (!one_folder).then(|| {
                ui::row(
                    "Basalt models",
                    Some(found(Engine::Basalt)),
                    folder(
                        "browse-models",
                        "Basalt models folder",
                        &f.basalt_models_dir,
                    ),
                )
            }),
            Some(ui::row(
                "ninfer",
                Some(release(Engine::Ninfer)),
                folder("browse-ninfer", "ninfer folder", &f.ninfer_dir),
            )),
            Some(ui::row(
                "NInfer-all",
                Some(release(Engine::NinferAll)),
                folder("browse-ninfer-all", "NInfer-all folder", &f.ninfer_all_dir),
            )),
            Some(ui::row(
                "llama.cpp",
                Some(release(Engine::LlamaCpp)),
                folder("browse-llama", "llama.cpp folder", &f.llama_dir),
            )),
            Some(ui::row(
                "strata-relic",
                Some("The unpacked release, with Strata's server in its folder “control”".into()),
                folder("browse-relic", "strata-relic folder", &f.relic_dir),
            )),
            Some(ui::row(
                "Strata",
                Some("The unpacked strata-control, with “strata.py” in it".into()),
                folder("browse-strata", "Strata folder", &f.strata_dir),
            )),
        ];
        ui::card(rows.into_iter().flatten())
    }

    fn models_in_own_folder(&self, engine: Engine) -> usize {
        let dir = self.config.models_dir(engine);
        let here = |pack: &&Pack| pack.engine == engine && pack.dir == dir;
        self.packs.iter().filter(here).count()
    }

    /// Let the user pick a folder for `input`.
    fn browse(&mut self, input: Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_folder(None, window, cx, move |this, path, window, cx| {
            let (f, config) = (&this.fields, this.config.clone());
            let config = if input == f.basalt_dir {
                Config {
                    basalt_dir: path,
                    ..config
                }
            } else if input == f.basalt_models_dir {
                Config {
                    basalt_models_dir: path,
                    ..config
                }
            } else if input == f.ninfer_dir {
                Config {
                    ninfer_dir: path,
                    ..config
                }
            } else if input == f.ninfer_all_dir {
                Config {
                    ninfer_all_dir: path,
                    ..config
                }
            } else if input == f.strata_dir {
                Config {
                    strata_dir: path,
                    ..config
                }
            } else if input == f.relic_dir {
                Config {
                    relic_dir: path,
                    ..config
                }
            } else {
                Config {
                    llama_dir: path,
                    ..config
                }
            };
            this.set_config(config, cx);
            this.sync(false, window, cx);
            this.rescan(window, cx);
        });
    }

    /// Let the user pick a folder, and go on with it if they do.
    pub(super) fn pick_folder(
        &mut self,
        button: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: button,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(picked) = picked.await else { return };
            let _ = this.update_in(cx, |this, window, cx| match picked {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.into_iter().next() {
                        then(this, path, window, cx);
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    let note = format!("The folder dialog did not open: {err:#}");
                    window.push_notification(Notification::error(note), cx);
                }
            });
        })
        .detach();
    }
}
