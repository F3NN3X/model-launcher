//! The form's fields, and keeping them and the settings the same.

use gpui_kit::component::{
    IndexPath,
    input::{InputEvent, InputState},
    select::{SelectEvent, SelectState},
};
use gpui_kit::{App, AppContext as _, Context, Entity, SharedString, Subscription, Window};

use super::Launcher;
use crate::{
    config::{AtOnce, Config, Theme},
    engine::Engine,
    family::Traits,
    packs::{self, Pack},
    preset::{Choice, ContextSize, Drafter, IdleUnload, Kv, NgramTable, Preset, Vision},
};

pub(super) type Options = SelectState<Vec<SharedString>>;

pub(super) struct Fields {
    pub name: Entity<InputState>,
    pub model: Entity<Options>,
    pub context: Entity<Options>,
    pub kv: Entity<Options>,
    pub drafter: Entity<Options>,
    pub ngram_table: Entity<Options>,
    pub idle_unload: Entity<Options>,
    pub vision: Entity<Options>,
    pub ram_cap: Entity<InputState>,
    pub parallel: Entity<InputState>,
    pub extra_options: Entity<InputState>,
    pub lora: Entity<Options>,
    /// The files that it lists, after an empty one for none.
    pub adapters: Vec<String>,
    /// The name of its own that the preset is served as.
    pub own_id: Entity<InputState>,
    /// To connect to a server elsewhere.
    pub server: Entity<InputState>,
    pub server_key: Entity<InputState>,
    pub basalt_dir: Entity<InputState>,
    pub basalt_models_dir: Entity<InputState>,
    /// Used on Enter or when left, since half a path is another folder.
    pub models_folder: Entity<InputState>,
    pub ninfer_dir: Entity<InputState>,
    pub ninfer_all_dir: Entity<InputState>,
    pub llama_dir: Entity<InputState>,
    pub relic_dir: Entity<InputState>,
    pub strata_dir: Entity<InputState>,
    /// Used with its button or Enter, as every app has to follow.
    pub model_id: Entity<InputState>,
    pub port: Entity<InputState>,
    /// Only for typing a new one; a saved token is never shown.
    pub token: Entity<InputState>,
    pub idle_stop: Entity<Options>,
    pub theme: Entity<Options>,
    pub downloads_at_once: Entity<Options>,
    pub download_limit: Entity<InputState>,
    /// The engine and the model whose choices the selects list.
    engine: Engine,
    pub traits: Traits,
}

const THEMES: [(Theme, &str); 3] = [
    (Theme::System, "As in Windows"),
    (Theme::Dark, "Dark"),
    (Theme::Light, "Light"),
];
const IDLE_STOPS: [(IdleUnload, &str); 5] = [
    (IdleUnload(0), "Never"),
    (IdleUnload(300), "After 5 minutes"),
    (IdleUnload(900), "After 15 minutes"),
    (IdleUnload(1800), "After 30 minutes"),
    (IdleUnload(3600), "After 1 hour"),
];
const NO_ADAPTER: &str = "None";
const AT_ONCE: [(AtOnce, &str); 5] = [
    (AtOnce(1), "1"),
    (AtOnce(2), "2"),
    (AtOnce(3), "3"),
    (AtOnce(4), "4"),
    (AtOnce(8), "8"),
];

impl Fields {
    pub fn new(
        config: &Config,
        packs: &[Pack],
        window: &mut Window,
        cx: &mut Context<Launcher>,
    ) -> (Self, Vec<Subscription>) {
        let engine = config.preset().engine;
        let traits = config.traits(config.preset()).unwrap_or_default();
        let mut subs = Vec::new();
        let mut form = Form {
            engine,
            traits: traits.clone(),
            subs: &mut subs,
            window,
            cx,
        };
        let fields = Self {
            model: form.model(packs),
            name: form.text(|c, s| {
                c.with_preset(|p| Preset {
                    name: s.into(),
                    ..p
                })
            }),
            context: form.choice(|p, context: ContextSize| Preset { context, ..p }),
            kv: form.choice(|p, kv: Kv| Preset { kv, ..p }),
            drafter: form.choice(|p, drafter: Drafter| Preset { drafter, ..p }),
            ngram_table: form.choice(|p, ngram_table: NgramTable| Preset { ngram_table, ..p }),
            idle_unload: form.choice(|p, idle_unload_secs: IdleUnload| Preset {
                idle_unload_secs,
                ..p
            }),
            vision: form.choice(|p, vision: Vision| Preset { vision, ..p }),
            ram_cap: form.number(|c, n| {
                let ram_cap_gib = (n <= 1024).then_some(n)?;
                Some(c.with_preset(|p| Preset { ram_cap_gib, ..p }))
            }),
            parallel: form.number(|c, n| {
                let parallel = (1..=64).contains(&n).then_some(n)?;
                Some(c.with_preset(|p| Preset { parallel, ..p }))
            }),
            extra_options: form.text(|c, s| {
                c.with_preset(|p| Preset {
                    extra_options: s.into(),
                    ..p
                })
            }),
            lora: form.lora(),
            adapters: vec![String::new()],
            own_id: form.text(|c, s| {
                c.with_preset(|p| Preset {
                    own_id: s.trim().into(),
                    ..p
                })
            }),
            server: form.for_connect("http://192.168.1.5:11434", false),
            server_key: form.for_connect("Key, if any", true),
            basalt_dir: form.text(|c, s| Config {
                basalt_dir: s.trim().into(),
                ..c
            }),
            basalt_models_dir: form.text(|c, s| Config {
                basalt_models_dir: s.trim().into(),
                ..c
            }),
            models_folder: form.models_folder(),
            ninfer_dir: form.text(|c, s| Config {
                ninfer_dir: s.trim().into(),
                ..c
            }),
            ninfer_all_dir: form.text(|c, s| Config {
                ninfer_all_dir: s.trim().into(),
                ..c
            }),
            llama_dir: form.text(|c, s| Config {
                llama_dir: s.trim().into(),
                ..c
            }),
            relic_dir: form.text(|c, s| Config {
                relic_dir: s.trim().into(),
                ..c
            }),
            strata_dir: form.text(|c, s| Config {
                strata_dir: s.trim().into(),
                ..c
            }),
            model_id: form.model_id(),
            port: form.number(|c, n| {
                let port = u16::try_from(n).ok().filter(|port| *port > 0)?;
                Some(Config { port, ..c })
            }),
            token: form.token(),
            idle_stop: form.setting(&IDLE_STOPS, |c, idle_stop_secs| Config {
                idle_stop_secs,
                ..c
            }),
            theme: form.setting(&THEMES, |c, theme| Config { theme, ..c }),
            downloads_at_once: form.setting(&AT_ONCE, |c, downloads_at_once| Config {
                downloads_at_once,
                ..c
            }),
            download_limit: form.number(|c, n| {
                let download_limit = (n <= 100_000).then_some(n)?;
                Some(Config {
                    download_limit,
                    ..c
                })
            }),
            engine,
            traits,
        };
        (fields, subs)
    }
}

/// Makes fields that change the settings whenever their value is usable.
struct Form<'a, 'b> {
    engine: Engine,
    traits: Traits,
    subs: &'a mut Vec<Subscription>,
    window: &'a mut Window,
    cx: &'a mut Context<'b, Launcher>,
}

impl Form<'_, '_> {
    fn model(&mut self, packs: &[Pack]) -> Entity<Options> {
        let state = self.select(pack_labels(packs));
        let sub = self.cx.subscribe_in(
            &state,
            self.window,
            |this, state, _: &SelectEvent<Vec<SharedString>>, window, cx| {
                let ix = state.read(cx).selected_index(cx).map(|ix| ix.row);
                let Some(pack) = ix.and_then(|ix| this.packs.get(ix)).cloned() else {
                    return;
                };
                let preset = this.config.preset().clone();
                let preset = this.with_pack(preset, &pack, cx);
                this.edit(cx, |_| preset);
                this.sync(false, window, cx);
            },
        );
        self.subs.push(sub);
        state
    }

    fn lora(&mut self) -> Entity<Options> {
        let state = self.select(vec![NO_ADAPTER.into()]);
        let sub = self.cx.subscribe_in(
            &state,
            self.window,
            |this, state, _: &SelectEvent<Vec<SharedString>>, _, cx| {
                let ix = state.read(cx).selected_index(cx).map(|ix| ix.row);
                let lora = ix.and_then(|ix| this.fields.adapters.get(ix)).cloned();
                if let Some(lora) = lora {
                    this.edit(cx, |p| Preset { lora, ..p });
                }
            },
        );
        self.subs.push(sub);
        state
    }

    fn select(&mut self, labels: Vec<SharedString>) -> Entity<Options> {
        let window = &mut *self.window;
        self.cx.new(|cx| SelectState::new(labels, None, window, cx))
    }

    fn choice<T: Choice>(
        &mut self,
        apply: impl Fn(Preset, T) -> Preset + 'static,
    ) -> Entity<Options> {
        let state = self.select(choice_labels::<T>(self.engine, &self.traits));
        let sub = self.cx.subscribe_in(
            &state,
            self.window,
            move |this, state, _: &SelectEvent<Vec<SharedString>>, window, cx| {
                let ix = state.read(cx).selected_index(cx).map(|ix| ix.row);
                let options = T::offered(this.fields.engine, &this.fields.traits);
                if let Some(choice) = ix.and_then(|ix| options.get(ix)) {
                    this.edit(cx, |p| apply(p, *choice));
                    // One setting can change another.
                    this.sync(false, window, cx);
                }
            },
        );
        self.subs.push(sub);
        state
    }

    /// A list for a setting that is not a preset's.
    fn setting<T: Copy + PartialEq + 'static>(
        &mut self,
        choices: &'static [(T, &'static str)],
        apply: fn(Config, T) -> Config,
    ) -> Entity<Options> {
        let state = self.select(choices.iter().map(|(_, label)| (*label).into()).collect());
        let sub = self.cx.subscribe_in(
            &state,
            self.window,
            move |this, state, _: &SelectEvent<Vec<SharedString>>, window, cx| {
                let ix = state.read(cx).selected_index(cx).map(|ix| ix.row);
                if let Some((choice, _)) = ix.and_then(|ix| choices.get(ix)) {
                    this.set_config(apply(this.config.clone(), *choice), cx);
                    this.apply_look(window, cx);
                }
            },
        );
        self.subs.push(sub);
        state
    }

    fn token(&mut self) -> Entity<InputState> {
        let window = &mut *self.window;
        let state = self
            .cx
            .new(|cx| InputState::new(window, cx).masked(true).placeholder("hf_…"));
        let sub = self.cx.subscribe_in(
            &state,
            self.window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.save_token(window, cx);
                }
            },
        );
        self.subs.push(sub);
        state
    }

    fn for_connect(&mut self, hint: &'static str, masked: bool) -> Entity<InputState> {
        let window = &mut *self.window;
        let state = self
            .cx
            .new(|cx| InputState::new(window, cx).masked(masked).placeholder(hint));
        let sub = self.cx.subscribe_in(
            &state,
            self.window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.connect(window, cx);
                }
            },
        );
        self.subs.push(sub);
        state
    }

    fn model_id(&mut self) -> Entity<InputState> {
        let window = &mut *self.window;
        let state = self.cx.new(|cx| InputState::new(window, cx));
        let sub = self.cx.subscribe_in(
            &state,
            self.window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.ask_new_model_id(window, cx),
                // For the button beside it.
                InputEvent::Change => cx.notify(),
                _ => {}
            },
        );
        self.subs.push(sub);
        state
    }

    fn models_folder(&mut self) -> Entity<InputState> {
        let window = &mut *self.window;
        let state = self
            .cx
            .new(|cx| InputState::new(window, cx).placeholder("Each engine has its own"));
        let sub = self.cx.subscribe_in(
            &state,
            self.window,
            |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                    let text = state.read(cx).value().trim().to_string();
                    this.set_models_folder(&text, window, cx);
                }
            },
        );
        self.subs.push(sub);
        state
    }

    fn text(&mut self, apply: impl Fn(Config, &str) -> Config + 'static) -> Entity<InputState> {
        let window = &mut *self.window;
        let state = self.cx.new(|cx| InputState::new(window, cx));
        self.on_text(&state, move |config, s| Some(apply(config, s)));
        state
    }

    fn number(
        &mut self,
        apply: impl Fn(Config, u32) -> Option<Config> + 'static,
    ) -> Entity<InputState> {
        let window = &mut *self.window;
        let state = self.cx.new(|cx| {
            InputState::new(window, cx)
                .validate(|s, _| s.is_empty() || s.parse::<u32>().is_ok())
                .step(1.0)
        });
        self.on_text(&state, move |config, s| apply(config, s.parse().ok()?));
        state
    }

    fn on_text(
        &mut self,
        state: &Entity<InputState>,
        apply: impl Fn(Config, &str) -> Option<Config> + 'static,
    ) {
        let sub = self.cx.subscribe_in(
            state,
            self.window,
            move |this, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let text = state.read(cx).value().to_string();
                    if let Some(config) = apply(this.config.clone(), &text) {
                        this.set_config(config, cx);
                    }
                }
                // Text that was not usable goes back to the setting in use.
                InputEvent::Blur => {
                    this.rescan(window, cx);
                    this.sync(false, window, cx);
                }
                _ => {}
            },
        );
        self.subs.push(sub);
    }
}

impl Launcher {
    /// List the models again, after a change to the packs.
    pub(super) fn relist_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let labels = pack_labels(&self.packs);
        self.fields
            .model
            .update(cx, |s, cx| s.set_items(labels, window, cx));
        self.sync(false, window, cx);
    }

    /// Push the settings into the form. With `force` every field is rewritten
    /// (another preset was selected); otherwise only those that differ, so
    /// typing "08" is not clobbered by the stored 8.
    pub(super) fn sync(&mut self, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (f, c) = (&mut self.fields, &self.config);
        let p = c.preset();
        let traits = c.traits(p).unwrap_or_default();
        if (f.engine, &f.traits) != (p.engine, &traits) {
            (f.engine, f.traits) = (p.engine, traits);
            relist::<ContextSize>(&f.context, f, window, cx);
            relist::<Kv>(&f.kv, f, window, cx);
            relist::<Drafter>(&f.drafter, f, window, cx);
        }
        let mut adapters = vec![String::new()];
        adapters.extend(c.adapters(p));
        if !adapters.contains(&p.lora) {
            // It was deleted, which a start then says.
            adapters.push(p.lora.clone());
        }
        if f.adapters != adapters {
            let label = |file: &String| match file.as_str() {
                "" => NO_ADAPTER.into(),
                file => packs::name(file).to_string().into(),
            };
            let labels = adapters.iter().map(label).collect();
            f.lora.update(cx, |s, cx| s.set_items(labels, window, cx));
            f.adapters = adapters;
        }
        let lora = f.adapters.iter().position(|file| *file == p.lora);
        set_index(&f.lora, lora, window, cx);
        set_text(&f.name, &p.name, force, window, cx);
        set_text(&f.extra_options, &p.extra_options, force, window, cx);
        set_text(&f.own_id, &p.own_id, force, window, cx);
        set_number(&f.ram_cap, p.ram_cap_gib, force, window, cx);
        set_number(&f.parallel, p.parallel, force, window, cx);
        for (field, dir) in [
            (&f.basalt_dir, &c.basalt_dir),
            (&f.basalt_models_dir, &c.basalt_models_dir),
            (&f.ninfer_dir, &c.ninfer_dir),
            (&f.ninfer_all_dir, &c.ninfer_all_dir),
            (&f.llama_dir, &c.llama_dir),
            (&f.relic_dir, &c.relic_dir),
            (&f.strata_dir, &c.strata_dir),
        ] {
            set_text(field, &dir.to_string_lossy(), force, window, cx);
        }
        let all = c.models_folder.clone().unwrap_or_default();
        set_text(&f.models_folder, &all.to_string_lossy(), force, window, cx);
        if force {
            set_text(&f.model_id, &c.model_id, true, window, cx);
        }
        set_number(&f.port, c.port.into(), force, window, cx);
        set_number(&f.download_limit, c.download_limit, force, window, cx);
        set_setting(&f.idle_stop, &IDLE_STOPS, c.idle_stop_secs, window, cx);
        set_setting(&f.theme, &THEMES, c.theme, window, cx);
        set_setting(
            &f.downloads_at_once,
            &AT_ONCE,
            c.downloads_at_once,
            window,
            cx,
        );
        let model_ix = self
            .packs
            .iter()
            .position(|pack| pack.engine == p.engine && pack.file == p.model);
        set_index(&f.model, model_ix, window, cx);
        set_choice(&f.context, f, p.context, window, cx);
        set_choice(&f.kv, f, p.kv, window, cx);
        set_choice(&f.drafter, f, p.drafter, window, cx);
        set_choice(&f.ngram_table, f, p.ngram_table, window, cx);
        set_choice(&f.idle_unload, f, p.idle_unload_secs, window, cx);
        set_choice(&f.vision, f, p.vision, window, cx);
    }
}

fn pack_labels(packs: &[Pack]) -> Vec<SharedString> {
    packs
        .iter()
        .map(|p| format!("{} · {}", packs::name(&p.file), p.engine.name()).into())
        .collect()
}

fn choice_labels<T: Choice>(engine: Engine, traits: &Traits) -> Vec<SharedString> {
    T::offered(engine, traits)
        .iter()
        .map(|c| c.label().into())
        .collect()
}

fn relist<T: Choice>(state: &Entity<Options>, f: &Fields, window: &mut Window, cx: &mut App) {
    let labels = choice_labels::<T>(f.engine, &f.traits);
    state.update(cx, |s, cx| s.set_items(labels, window, cx));
}

fn set_text(
    state: &Entity<InputState>,
    value: &str,
    force: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if force || state.read(cx).value().trim() != value.trim() {
        state.update(cx, |s, cx| s.set_value(value.to_string(), window, cx));
    }
}

fn set_number(
    state: &Entity<InputState>,
    value: u32,
    force: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let current = state.read(cx).value().parse::<u32>().ok();
    if force || current != Some(value) {
        state.update(cx, |s, cx| s.set_value(value.to_string(), window, cx));
    }
}

fn set_choice<T: Choice>(
    state: &Entity<Options>,
    f: &Fields,
    value: T,
    window: &mut Window,
    cx: &mut App,
) {
    let options = T::offered(f.engine, &f.traits);
    let ix = options.iter().position(|c| *c == value);
    set_index(state, ix, window, cx);
}

fn set_setting<T: PartialEq>(
    state: &Entity<Options>,
    choices: &[(T, &str)],
    value: T,
    window: &mut Window,
    cx: &mut App,
) {
    let ix = choices.iter().position(|(choice, _)| *choice == value);
    set_index(state, ix, window, cx);
}

fn set_index(state: &Entity<Options>, ix: Option<usize>, window: &mut Window, cx: &mut App) {
    if state.read(cx).selected_index(cx).map(|ix| ix.row) != ix {
        state.update(cx, |s, cx| {
            s.set_selected_index(ix.map(IndexPath::new), window, cx)
        });
    }
}
