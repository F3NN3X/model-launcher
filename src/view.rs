//! The window: presets in the sidebar, the chosen page, and the server bar.

use gpui_kit::component::{
    TitleBar, WindowExt as _, h_flex, notification::Notification, scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, WindowAppearance, div, px,
};

use crate::{
    apps,
    config::{Config, ConfigFile, Theme},
    engine::Engine,
    fit,
    jobs::Jobs,
    launch::{self, Launch},
    monitor::{LowRamAlarm, Monitor},
    packs::{self, Pack},
    preset::Preset,
    server::{Server, Status},
    startup, transfer, ui,
    usage::Usage,
};

mod app_update;
mod apps_page;
mod background;
mod engines_page;
mod form;
mod guide;
mod hub_fit;
mod hub_page;
mod log_page;
mod model_updates;
mod models_page;
mod on_demand;
mod preset_files;
mod preset_page;
mod server_bar;
mod settings_page;
mod sharing;
mod sidebar;
mod speed;
mod token;
mod usage_page;

use app_update::AppUpdate;
pub use background::{Opening, open};
use engines_page::Engines;
use form::Fields;
use hub_page::Hub;
use model_updates::ModelUpdates;
use on_demand::OnDemand;
use sharing::Sharing;
use speed::Test;
use token::Token;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    /// The first steps, for someone new.
    Guide,
    Preset,
    Log,
    Usage,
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
    on_demand: OnDemand,
    usage: Usage,
    /// How many days the usage page looks back.
    usage_days: i64,
    /// Models that were downloaded and have no preset yet.
    fresh: Vec<(Engine, String)>,
    /// The guide is under way.
    in_guide: bool,
    /// The presets were checked against their models since the last scan.
    adapted: bool,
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
            cx.observe_window_appearance(window, |this, window, cx| this.apply_look(window, cx)),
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
            on_demand: OnDemand::new(window, cx),
            usage: Usage::load(),
            usage_days: 7,
            fresh: Vec::new(),
            in_guide: false,
            adapted: false,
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
        view.apply_look(window, cx);
        view.update_tray(cx);
        view.apply_download_settings(cx);
        view.sync_on_demand(cx);
        view.open_guide_if_new(cx);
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
        let before = std::mem::replace(&mut self.config, config);
        self.save_problem = self
            .file
            .save(&self.config)
            .err()
            .map(|err| format!("{err:#}").into());
        let now = &self.config;
        if (before.on_demand, before.port) != (now.on_demand, now.port) {
            self.sync_on_demand(cx);
        }
        let downloads = |c: &Config| (c.downloads_at_once, c.download_limit);
        if downloads(&before) != downloads(&self.config) {
            self.apply_download_settings(cx);
        }
        self.update_tray(cx);
        cx.notify();
    }

    fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(Preset) -> Preset) {
        let config = self.config.clone().with_preset(f);
        // What the model cannot do is not kept.
        let preset = config.traits(config.preset()).map_or_else(
            || config.preset().clone(),
            |traits| traits.settled(config.preset()),
        );
        self.set_config(config.with_preset(|_| preset), cx);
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
            Page::Guide => self.prepare_guide(cx),
            Page::Preset | Page::Log | Page::Usage => {}
        }
        cx.notify();
    }

    fn select(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_presets(self.config.clone().with_selected(ix), window, cx);
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.config.preset();
        let preset = match self.pack_of(now) {
            Some(pack) => self.with_pack(Preset::default(), pack, cx),
            None => Preset::default().with_model(now.engine, now.model.clone()),
        };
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
        self.adapted = false;
        self.adapt_presets(window, cx);
        self.relist_models(window, cx);
        cx.notify();
    }

    /// Start the selected preset, replacing the running server if there is one.
    /// Whether nothing kept it from that.
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.start_preset(&self.config.preset().clone(), window, cx)
    }

    fn start_preset(
        &mut self,
        preset: &Preset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let running = self.server.read(cx).launch().map(|running| running.port);
        let own_ports: Vec<u16> = running.into_iter().chain(self.on_demand.port()).collect();
        let launch = Launch::new(&self.config, preset);
        match (launch::problem(&self.config, preset, &own_ports), running) {
            // The running server is fine, so its status stays as it is.
            (Some(why), Some(_)) => {
                window.push_notification(Notification::error(why), cx);
                false
            }
            (Some(why), None) => {
                self.server.update(cx, |server, cx| server.refuse(why, cx));
                false
            }
            (None, running) => {
                self.update_apps(launch.model, window, cx);
                self.on_demand.held = false;
                let config = Config {
                    last_run: Some(preset.name.clone()),
                    ..self.config.clone()
                };
                self.set_config(config, cx);
                self.server.update(cx, |server, cx| match running {
                    Some(_) => server.restart(launch, cx),
                    None => server.start(launch, cx),
                });
                self.check_apps(cx);
                true
            }
        }
    }

    /// The video memory free now, unless a server of this app holds some of it.
    fn free_vram(&self, cx: &gpui_kit::App) -> Option<u64> {
        let (used, total) = self.monitor.read(cx).memory().vram?;
        let is_ours = self.server.read(cx).launch().is_some();
        (!is_ours).then_some(((total - used) * f64::from(1 << 30)) as u64)
    }

    /// Why `preset` probably does not fit in the video memory, and the settings
    /// that would, if there are any.
    fn shortage(&self, preset: &Preset, cx: &gpui_kit::App) -> Option<(String, Option<Preset>)> {
        let pc = self.pc(cx)??;
        let bytes = self.pack_of(preset)?.bytes;
        let why = fit::shortage(preset, bytes, pc, self.free_vram(cx))?;
        let fitted = fit::fitted(preset, bytes, pc);
        Some((why, (fitted != *preset).then_some(fitted)))
    }

    /// Give presets settings that their models can run, once this PC is known.
    /// Each kind of model takes other ones, and a preset may be from before the
    /// app knew that.
    fn adapt_presets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pc) = self.pc(cx).filter(|_| !self.adapted) else {
            return;
        };
        self.adapted = true;
        let config = self.config.clone();
        let presets = config
            .presets
            .iter()
            .map(|preset| match config.traits(preset) {
                Some(traits) => traits.adapted(preset, pc),
                None => preset.clone(),
            })
            .collect();
        self.set_config(Config { presets, ..config }, cx);
        self.sync(false, window, cx);
    }

    /// `preset` for the model `pack`: with the settings it had if it was for a
    /// model of the same kind, and otherwise with the best ones for this PC.
    fn with_pack(&self, preset: Preset, pack: &Pack, cx: &gpui_kit::App) -> Preset {
        let pc = self.pc(cx).flatten();
        let was_for = self.config.traits(&preset);
        let engine = preset.engine;
        let preset = preset.with_model(pack.engine, pack.file.clone());
        match self.config.traits(&preset) {
            Some(now) if was_for.is_some_and(|was| was.is_kin(&now)) => now.adapted(&preset, pc),
            Some(now) => now.best(&preset, pc),
            None if engine == pack.engine => preset,
            None => pc.map_or(preset.clone(), |pc| fit::fitted(&preset, pack.bytes, pc)),
        }
    }

    /// The selected preset with the best settings for its model and this PC;
    /// `None` if it has them.
    fn recommended(&self, cx: &gpui_kit::App) -> Option<Preset> {
        let now = self.config.preset();
        let pc = self.pc(cx).flatten();
        let best = match self.config.traits(now) {
            Some(traits) => traits.best(now, pc),
            None => {
                let pack = self.pack_of(now).filter(|pack| pack.engine.is_ninfer())?;
                let usual = Preset::default().with_model(pack.engine, pack.file.clone());
                let usual = Preset {
                    context: usual.context,
                    kv: usual.kv,
                    drafter: usual.drafter,
                    vision: usual.vision,
                    ..now.clone()
                };
                pc.map_or(usual.clone(), |pc| fit::fitted(&usual, pack.bytes, pc))
            }
        };
        (best != *now).then_some(best)
    }

    fn use_recommended(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(best) = self.recommended(cx) {
            let note = format!("Now uses {}", best.summary());
            self.edit(cx, |_| best);
            self.sync(false, window, cx);
            window.push_notification(Notification::success(note), cx);
        }
    }

    fn pack_of(&self, preset: &Preset) -> Option<&Pack> {
        self.packs
            .iter()
            .find(|pack| pack.engine == preset.engine && pack.file == preset.model)
    }

    /// Start the selected preset, but ask first if it will probably not fit.
    fn start_or_ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((why, fitted)) = self.shortage(self.config.preset(), cx) else {
            self.start(window, cx);
            return;
        };
        let hint = match fitted {
            Some(_) => " “Use settings that fit” on the preset's page changes them.",
            None => "",
        };
        let view = cx.entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let view = view.clone();
            alert
                .title("This will probably not fit")
                .description(format!("{why}. This is an estimate.{hint}"))
                .show_cancel(true)
                .ok_text("Start anyway")
                .on_ok(move |_, window, cx| {
                    view.update(cx, |view, cx| view.start(window, cx));
                    true
                })
        });
    }

    /// Dark or light, as set or as in Windows.
    fn apply_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let light = match self.config.theme {
            Theme::Dark => false,
            Theme::Light => true,
            Theme::System => matches!(
                window.appearance(),
                WindowAppearance::Light | WindowAppearance::VibrantLight
            ),
        };
        if light != ui::is_light() {
            ui::apply_theme(light, cx);
            window.refresh();
        }
    }

    fn apply_download_settings(&mut self, cx: &mut Context<Self>) {
        transfer::set_speed_limit(u64::from(self.config.download_limit) * 1_000_000);
        let at_once = self.config.downloads_at_once.0;
        self.jobs
            .update(cx, |jobs, cx| jobs.set_at_once(at_once, cx));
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
            Page::Guide => scrolling(self.save_warning(), self.guide_page(cx)),
            Page::Usage => scrolling(self.save_warning(), self.usage_page(cx)),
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
