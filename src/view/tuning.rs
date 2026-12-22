//! Trying settings for the selected preset, one start after the other, and
//! offering the fastest. Nothing is changed until the user takes one.

use gpui_kit::component::{Disableable as _, Sizable as _, button::Button, h_flex};
use gpui_kit::{AnyElement, Context, ParentElement as _, SharedString, Styled as _, Window, px};

use super::{
    Launcher,
    speed::{Run, Test, What, figures},
};
use crate::{
    bench::{self, Speed},
    engine::Engine,
    fit,
    launch::Launch,
    preset::{Choice as _, ContextSize, Drafter, Kv, Preset},
    server::Status,
    tune::{self, Choices, Try},
    ui,
};

pub(super) struct Tuning {
    /// The preset as it was when this began.
    base: Preset,
    choices: Choices,
    tries: Vec<Try>,
    is_on: bool,
    /// What its server ran before, to go back to.
    before: Option<Launch>,
    /// The settings that are not tried. With others the tries say nothing.
    rest: String,
}

/// The same for presets that differ only in what is tried.
fn rest_of(preset: &Preset) -> String {
    let usual = Preset::default();
    let rest = Preset {
        drafter: usual.drafter,
        kv: usual.kv,
        context: usual.context,
        ..preset.clone()
    };
    rest.settings_id()
}

impl Tuning {
    fn is_of(&self, preset: &Preset) -> bool {
        self.base.name == preset.name && self.rest == rest_of(preset)
    }
}

impl Launcher {
    fn begin_tuning(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let preset = self.config.preset();
        let engine = preset.engine;
        let traits = self.config.traits(preset);
        let base = match &traits {
            Some(traits) => traits.settled(preset),
            None => preset.clone(),
        };
        let traits = traits.unwrap_or_default();
        let mut contexts = ContextSize::offered(engine, &traits);
        contexts.retain(|context| context.0 >= bench::CONTEXT);
        let choices = Choices {
            // NInfer-all picks its own.
            drafters: match engine {
                Engine::NinferAll => Vec::new(),
                _ => Drafter::offered(engine, &traits),
            },
            kvs: Kv::offered(engine, &traits),
            contexts,
        };
        self.tuning = Some(Tuning {
            before: self.shown_server().read(cx).launch().cloned(),
            rest: rest_of(preset),
            base,
            choices,
            tries: Vec::new(),
            is_on: true,
        });
        self.try_next(window, cx);
    }

    /// Start with the next settings, or end once enough were tried.
    fn try_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pc = self.pc(cx).flatten();
        let bytes = self.tuning.as_ref().and_then(|tuning| {
            let pack = self.pack_of(&tuning.base)?;
            Some(pack.bytes)
        });
        let Some(tuning) = self.tuning.as_mut().filter(|tuning| tuning.is_on) else {
            return;
        };
        let next = loop {
            let Some(next) = tune::next(&tuning.base, &tuning.tries, &tuning.choices) else {
                break None;
            };
            let why = pc
                .zip(bytes)
                .and_then(|(pc, bytes)| fit::shortage(&next, bytes, pc, None));
            match why.filter(|_| !tuning.tries.is_empty()) {
                // Not worth the minute that a failed start takes.
                Some(why) => tuning.tries.push(Try {
                    preset: next,
                    speed: Err(why),
                }),
                None => break Some(next),
            }
        };
        let Some(next) = next.filter(|_| !self.servers.quitting) else {
            return self.end_tuning(cx);
        };
        let launch = Launch::new(&self.config, &next);
        let runs = self.server_of(&next).is_some_and(|server| {
            let running = server.read(cx).launch();
            running.is_some_and(|running| running.same_server(&launch))
        });
        if !runs && !self.launch_preset(&next, false, window, cx) {
            return self.end_tuning(cx);
        }
        self.test = Test::Waiting(Run::new(What::Tuning, next));
        self.go_on_with_test(window, cx);
        cx.notify();
    }

    pub(super) fn on_tried(
        &mut self,
        preset: Preset,
        speed: Result<Speed, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.test = Test::None;
        if let Some(tuning) = &mut self.tuning {
            tuning.tries.push(Try { preset, speed });
        }
        self.try_next(window, cx);
    }

    /// Go back to what ran before. The tries stay to choose from.
    pub(super) fn end_tuning(&mut self, cx: &mut Context<Self>) {
        self.test = Test::None;
        let Some(tuning) = self.tuning.as_mut().filter(|tuning| tuning.is_on) else {
            return;
        };
        tuning.is_on = false;
        let (base, before) = (tuning.base.clone(), tuning.before.clone());
        cx.notify();
        let Some(server) = self.server_of(&base).cloned() else {
            return;
        };
        if self.servers.quitting {
            return;
        }
        let Some(before) = before else {
            return server.update(cx, |server, cx| server.stop(cx));
        };
        let now = server.read(cx);
        // One that is stopping is about to start with the next settings.
        let is_back = *now.status() != Status::Stopping
            && now.launch().is_some_and(|now| now.same_server(&before));
        if !is_back {
            self.relaunch(&server, before, cx);
        }
    }

    /// Follow a new name of the preset, and end once it is gone or for another
    /// model. `was` are the presets before the change.
    pub(super) fn check_tuning(&mut self, was: &[Preset], cx: &mut Context<Self>) {
        let Some(tuning) = &mut self.tuning else {
            return;
        };
        let now = &self.config.presets;
        if now.iter().any(|preset| tuning.is_of(preset)) {
            return;
        }
        let ix = was.iter().position(|preset| tuning.is_of(preset));
        let renamed = ix
            .filter(|_| was.len() == now.len())
            .and_then(|ix| now.get(ix))
            .filter(|preset| tuning.rest == rest_of(preset));
        match renamed {
            Some(preset) => tuning.base.name = preset.name.clone(),
            None => self.end_tuning(cx),
        }
    }

    /// What the server of `id` ran before other settings were tried on it.
    pub(super) fn before_tuning(&self, id: &str) -> Option<&Launch> {
        let tuning = self.tuning.as_ref().filter(|_| self.is_tuned(id))?;
        tuning.before.as_ref()
    }

    /// End it without going back, as the user does something else with `id`.
    pub(super) fn leave_tuning(&mut self, id: &str) {
        if self.is_tuned(id)
            && let Some(tuning) = &mut self.tuning
        {
            tuning.is_on = false;
            self.test = Test::None;
        }
    }

    /// Whether settings are tried on the server of `id`, which then is not to be
    /// started for anyone else.
    pub(super) fn is_tuned(&self, id: &str) -> bool {
        let tuning = self.tuning.as_ref().filter(|tuning| tuning.is_on);
        tuning.is_some_and(|tuning| self.config.id_of(&tuning.base) == id)
    }

    fn use_tried(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let one = self.tuning.as_ref().and_then(|tuning| tuning.tries.get(ix));
        let Some(Try { preset, speed }) = one.cloned() else {
            return;
        };
        let (drafter, kv, context) = (preset.drafter, preset.kv, preset.context);
        self.edit(cx, |p| Preset {
            drafter,
            kv,
            context,
            ..p
        });
        if let Ok(speed) = speed {
            let settings = self.config.preset().settings_id();
            self.edit(cx, |p| Preset {
                speed: Some(Speed { settings, ..speed }),
                ..p
            });
        }
        self.sync(false, window, cx);
    }

    pub(super) fn tuning_rows(&self, is_short: bool, cx: &Context<Self>) -> Vec<AnyElement> {
        let preset = self.config.preset();
        if preset.engine == Engine::Other {
            return Vec::new();
        }
        let tuning = self.tuning.as_ref();
        let own = tuning.filter(|tuning| tuning.is_of(preset));
        let on = own.filter(|tuning| tuning.is_on);
        let about: SharedString = match (on, &self.test) {
            (Some(tuning), Test::Waiting(run) | Test::Running(run)) => {
                let count = tuning.tries.len() + 1;
                format!("Try {count}: {}", tune::name(&run.preset)).into()
            }
            _ => "Tries drafters, KV caches and contexts, with a start for each. Takes some minutes, and requests to the model fail meanwhile".into(),
        };
        let button = match on {
            Some(_) => Button::new("end-tuning")
                .label("Cancel")
                .accessibility_label("Cancel looking for the fastest settings")
                .on_click(cx.listener(|this, _, _, cx| this.end_tuning(cx))),
            None => Button::new("begin-tuning")
                .label("Find")
                .accessibility_label("Find the fastest settings")
                .disabled(!self.test.is_none() || is_short)
                .on_click(cx.listener(|this, _, window, cx| this.begin_tuning(window, cx))),
        };
        let first = ui::row("Fastest settings", Some(about), button.outline().small());
        let tries = own.map_or(&[][..], |tuning| &tuning.tries);
        let best = tune::best(tries).filter(|_| on.is_none());
        let now = (preset.drafter, preset.kv, preset.context);
        let rows = tries.iter().enumerate().map(|(ix, one)| {
            let name = tune::name(&one.preset);
            let about = match &one.speed {
                Ok(speed) => figures(speed),
                Err(why) => why.clone(),
            };
            let is_best = best.is_some_and(|best| std::ptr::eq(best, one));
            let of_it = (one.preset.drafter, one.preset.kv, one.preset.context);
            let is_now = of_it == now;
            let can_use = one.speed.is_ok() && on.is_none();
            let controls = h_flex()
                .gap(px(8.))
                .children(is_best.then(|| ui::tag("Fastest", ui::color::positive())))
                .children(can_use.then(|| {
                    Button::new(("use-tried", ix))
                        .label(if is_now { "In use" } else { "Use" })
                        .accessibility_label(format!("Use {name}"))
                        .outline()
                        .small()
                        .disabled(is_now)
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.use_tried(ix, window, cx)),
                        )
                }));
            ui::row(name.clone(), Some(about.into()), controls)
        });
        std::iter::once(first).chain(rows).collect()
    }
}
