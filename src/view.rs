//! The window: presets in the sidebar, the chosen page, and the server bar.

use gpui_kit::component::{
    TitleBar, WindowExt as _, h_flex, notification::Notification, scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div, px,
};

use crate::{
    apps,
    config::{Config, ConfigFile},
    engine::Engine,
    jobs::Jobs,
    launch::{self, Launch},
    monitor::{LowRamAlarm, Monitor},
    packs::{self, Pack},
    preset::Preset,
    server::{Server, Status},
    startup, ui,
};

mod app_update;
mod apps_page;
mod background;
mod engines_page;
mod form;
mod hub_fit;
mod hub_page;
mod log_page;
mod model_updates;
mod models_page;
mod preset_files;
mod preset_page;
mod server_bar;
mod settings_page;
mod sharing;
mod sidebar;
mod speed;
mod token;

use app_update::AppUpdate;
pub use background::{Opening, open};
use engines_page::Engines;
use form::Fields;
use hub_page::Hub;
use model_updates::ModelUpdates;
use sharing::Sharing;
use speed::Test;
use token::Token;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Preset,
    Log,
    Models,
    /// Finding models to download.
    Hub,
    Engines,
    Apps,
    Settings,
}

pub struct Launcher {
    file: ConfigFile,
    config: Config,
    /// Why the last change was not saved.
    save_problem: Option<SharedString>,
    packs: Vec<Pack>,
    /// N-gram tables, which some models need in a file beside them.
    tables: Vec<Pack>,
    jobs: Entity<Jobs>,
    hub: Hub,
    token: Token,
    model_updates: ModelUpdates,
    app_update: AppUpdate,
    engines: Engines,
    server: Entity<Server>,
    /// The status before the last change, to tell the user about a new one.
    seen_status: Status,
    sharing: Sharing,
    test: Test,
    monitor: Entity<Monitor>,
    low_ram: LowRamAlarm,
    starts_with_windows: bool,
    /// In the order of [`App::ALL`](apps::App::ALL).
    app_states: [apps::State; 4],
    page: Page,
    fields: Fields,
    _subscriptions: Vec<Subscription>,
}

impl Launcher {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (file, config) = ConfigFile::open(ConfigFile::default_path());
        let (tables, packs) = scan(&config);
        let jobs = cx.new(|_| Jobs::new(&config));
        let (hub, hub_subs) = Hub::new(window, cx);
        let server = cx.new(|_| Server::new());
        let monitor = cx.new(Monitor::new);
        let (fields, mut subs) = Fields::new(&config, &packs, window, cx);
        subs.extend(hub_subs);
        subs.extend([
            cx.observe(&jobs, |_, _, cx| cx.notify()),
            cx.subscribe_in(&jobs, window, Self::on_job_finished),
            cx.observe_in(&server, window, Self::on_server_change),
            cx.observe_in(&monitor, window, Self::on_memory_change),
            // A download may have finished while the window was in the back.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.rescan(window, cx);
                    this.check_apps(cx);
                }
            }),
        ]);

        let mut view = Self {
            file,
            config,
            save_problem: None,
            packs,
            tables,
            jobs,
            hub,
            token: Token::load(),
            model_updates: ModelUpdates::load(),
            app_update: AppUpdate::default(),
            engines: Engines::default(),
            server,
            seen_status: Status::Stopped,
            sharing: Sharing::default(),
            test: Test::default(),
            monitor,
            low_ram: LowRamAlarm::default(),
            starts_with_windows: startup::enabled(),
            app_states: [const { apps::State::NotFound }; 4],
            page: Page::Preset,
            fields,
            _subscriptions: subs,
        };
        view.sync(true, window, cx);
        view.update_tray(cx);
        if !view.config.managed.is_empty() {
            view.check_engines(cx);
        }
        view.sync_sharing(cx);
        view.look_for_app_update(cx);
        view.learn_from_sizes();
        view.check_models(cx);
        view
    }

    /// Replace the settings and save them.
    fn set_config(&mut self, config: Config, cx: &mut Context<Self>) {
        if config == self.config {
            return;
        }
        self.config = config;
        self.save_problem = self
            .file
            .save(&self.config)
            .err()
            .map(|err| format!("{err:#}").into());
        self.update_tray(cx);
        cx.notify();
    }

    fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(Preset) -> Preset) {
        self.set_config(self.config.clone().with_preset(f), cx);
    }

    fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        match page {
            Page::Hub => {
                self.search_hub(cx);
                self.read_sizes(cx);
            }
            Page::Engines => self.check_engines(cx),
            Page::Apps => self.check_apps(cx),
            Page::Settings => {
                self.starts_with_windows = startup::enabled();
                self.check_token(cx);
                self.sync_sharing(cx);
            }
            Page::Models => self.check_models(cx),
            Page::Preset | Page::Log => {}
        }
        cx.notify();
    }

    fn select(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_presets(self.config.clone().with_selected(ix), window, cx);
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.config.preset();
        let preset = Preset::default().with_model(now.engine, now.model.clone());
        self.replace_presets(self.config.clone().with_added(preset), window, cx);
    }

    fn duplicate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let preset = self.config.preset().clone();
        let copy = Preset {
            name: format!("{} copy", preset.name),
            ..preset
        };
        self.replace_presets(self.config.clone().with_added(copy), window, cx);
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_presets(self.config.clone().without_selected(), window, cx);
    }

    /// Take a config whose selected preset may be another one, and show it.
    fn replace_presets(&mut self, config: Config, window: &mut Window, cx: &mut Context<Self>) {
        self.set_config(config, cx);
        self.page = Page::Preset;
        self.sync(true, window, cx);
        cx.notify();
    }

    fn rescan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (tables, packs) = scan(&self.config);
        if packs == self.packs && tables == self.tables {
            return;
        }
        (self.tables, self.packs) = (tables, packs);
        self.relist_models(window, cx);
        cx.notify();
    }

    /// Start the selected preset, replacing the running server if there is one.
    /// Whether nothing kept it from that.
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let preset = self.config.preset();
        let own_port = self.server.read(cx).launch().map(|running| running.port);
        let launch = Launch::new(&self.config, preset);
        match (launch::problem(&self.config, preset, own_port), own_port) {
            // The running server is fine, so its status stays as it is.
            (Some(why), Some(_)) => {
                window.push_notification(Notification::error(why), cx);
                false
            }
            (Some(why), None) => {
                self.server.update(cx, |server, cx| server.refuse(why, cx));
                false
            }
            (None, own_port) => {
                self.update_apps(launch.model, window, cx);
                self.server.update(cx, |server, cx| match own_port {
                    Some(_) => server.restart(launch, cx),
                    None => server.start(launch, cx),
                });
                self.check_apps(cx);
                true
            }
        }
    }

    /// A banner while the settings cannot be saved.
    fn save_warning(&self) -> Option<impl IntoElement> {
        let why = self.file.problem().map(|p| {
            format!("{p}. Changes are not saved until config.toml is fixed and the app restarted.")
        });
        let why = why.or_else(|| {
            let problem = self.save_problem.as_ref()?;
            Some(format!("Settings were not saved: {problem}"))
        })?;
        Some(ui::note(why).border_color(ui::color::negative()))
    }
}

impl Render for Launcher {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page: AnyElement = match self.page {
            Page::Preset => scrolling(self.save_warning(), self.preset_page(cx)),
            Page::Models => scrolling(self.save_warning(), self.models_page(cx)),
            Page::Hub => scrolling(self.save_warning(), self.hub_page(cx)),
            Page::Engines => scrolling(self.save_warning(), self.engines_page(cx)),
            Page::Apps => scrolling(self.save_warning(), self.apps_page(cx)),
            Page::Settings => scrolling(self.save_warning(), self.settings_page(cx)),
            Page::Log => self.log_page(cx),
        };
        v_flex()
            .size_full()
            .bg(ui::color::page())
            .text_color(ui::color::text())
            .child(
                TitleBar::new()
                    .h(px(ui::TITLE_BAR_HEIGHT))
                    .pl(px(8.))
                    .child(
                        h_flex().gap(px(8.)).child(ui::logo(16.)).child(
                            ui::text(div(), ui::CAPTION)
                                .text_color(ui::color::text_secondary())
                                .child("Model Launcher"),
                        ),
                    ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(self.sidebar(cx))
                    .child(
                        // min_w_0: a long path must not widen the column past the window.
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(div().flex_1().min_h_0().w_full().child(page))
                            .child(self.server_bar(cx)),
                    ),
            )
    }
}

fn scrolling(warning: Option<impl IntoElement>, page: AnyElement) -> AnyElement {
    v_flex()
        .size_full()
        .overflow_y_scrollbar()
        .child(
            v_flex()
                .w_full()
                .min_w_0()
                .max_w(px(960.))
                .gap(px(24.))
                .px(px(32.))
                .py(px(24.))
                .children(warning)
                .child(page),
        )
        .into_any_element()
}

/// The n-gram tables and the models, one engine after the other.
fn scan(config: &Config) -> (Vec<Pack>, Vec<Pack>) {
    Engine::ALL
        .into_iter()
        .flat_map(|engine| {
            config
                .model_dirs(engine)
                .into_iter()
                .map(move |dir| (engine, dir))
        })
        .flat_map(|(engine, dir)| packs::scan(engine, &dir))
        .partition(Pack::is_table)
}
