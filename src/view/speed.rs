//! Testing how fast a preset is and whether it can code, and showing the results
//! of all presets together. For trying settings see `tuning`.

use std::sync::{
    Arc,
    atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed},
};

use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _, button::Button, notification::Notification,
};
use gpui_kit::{AnyElement, AppContext as _, Context, Div, IntoElement, SharedString, Window, div};

use super::Launcher;
use crate::{
    bench::{self, Speed},
    launch::Launch,
    preset::Preset,
    server::Status,
    trial::{self, Skills},
    ui,
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum What {
    Speed,
    /// Whether it does what coding tools ask of it.
    Skills,
    /// The speed of settings that are only tried.
    Tuning,
}

/// A test of one preset.
#[derive(Clone)]
pub(super) struct Run {
    id: u64,
    pub what: What,
    pub preset: Preset,
    /// How many tasks are done.
    done: Arc<AtomicUsize>,
}

impl Run {
    pub fn new(what: What, preset: Preset) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self {
            id: NEXT.fetch_add(1, Relaxed),
            what,
            preset,
            done: Arc::default(),
        }
    }
}

#[derive(Default)]
pub(super) enum Test {
    #[default]
    None,
    /// Until the server of its preset is ready.
    Waiting(Run),
    Running(Run),
}

impl Test {
    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    /// Whether the preset `name` is asked something now.
    pub fn asks(&self, name: &str) -> bool {
        matches!(self, Self::Running(run) if run.preset.name == name)
    }

    fn run(&self) -> Option<&Run> {
        match self {
            Self::None => None,
            Self::Waiting(run) | Self::Running(run) => Some(run),
        }
    }
}

enum Found {
    Speed(f32, f32),
    Skills(Skills),
}

impl Launcher {
    /// Test the selected preset, after starting it if need be.
    fn test(&mut self, what: What, window: &mut Window, cx: &mut Context<Self>) {
        let run = Run::new(what, self.config.preset().clone());
        if self.runs_selected(cx) {
            self.test = Test::Waiting(run);
            self.go_on_with_test(window, cx);
        } else if self.start(window, cx) {
            self.test = Test::Waiting(run);
            cx.notify();
        }
    }

    pub(super) fn runs_selected(&self, cx: &gpui_kit::App) -> bool {
        self.shown_server()
            .read(cx)
            .launch()
            .is_some_and(|running| running.same_server(&self.selected_launch()))
    }

    /// Begin the test that waits, or give it up if its server did not start.
    pub(super) fn go_on_with_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Test::Waiting(run) = &self.test else {
            return;
        };
        let run = run.clone();
        let is_tuning = run.what == What::Tuning;
        let Some(server) = self.server_of(&run.preset).map(|server| server.read(cx)) else {
            return self.end_test(cx);
        };
        match server.status() {
            // Asleep: the first request would also wait for the model.
            Status::Ready => {}
            Status::Starting(_) | Status::Stopping => return,
            Status::Asleep => {
                let note = "The model is unloaded. Use it once, then test again.";
                window.push_notification(Notification::warning(note), cx);
                return self.end_test(cx);
            }
            Status::Failed(why) if is_tuning => {
                let why = why.to_string();
                return self.on_tried(run.preset, Err(why), window, cx);
            }
            // By hand, or it did not start.
            Status::Stopped | Status::Failed(_) => return self.end_test(cx),
        }
        // Another preset or other settings may have been started meanwhile.
        let wanted = Launch::new(&self.config, &run.preset);
        let Some(launch) = server.launch().filter(|now| now.same_server(&wanted)) else {
            return self.end_test(cx);
        };
        // Through the door, which also knows the way to servers elsewhere.
        let (url, model) = (launch.public_url(), launch.model.id.clone());
        let is_here = launch.remote.is_none();
        let settings = run.preset.settings_id();
        self.test = Test::Running(run.clone());
        cx.spawn_in(window, async move |this, cx| {
            let (what, done, id) = (run.what, run.done.clone(), settings.clone());
            let found = cx
                .background_spawn(async move {
                    match what {
                        What::Skills => {
                            let step = |count| done.store(count, Relaxed);
                            trial::run(&url, &model, id, step).map(Found::Skills)
                        }
                        What::Speed | What::Tuning => {
                            bench::run(&url, &model).map(|(read, write)| Found::Speed(read, write))
                        }
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Another one may have taken its place, or none.
                if this.test.run().is_none_or(|now| now.id != run.id) {
                    return;
                }
                let name = &run.preset.name;
                let server = this.server_of(&run.preset).map(|server| server.read(cx));
                let is_still = server.is_some_and(|server| {
                    *server.status() != Status::Stopping
                        && server.launch().is_some_and(|now| now.same_server(&wanted))
                });
                let found = match found {
                    // Others may have answered a part of it.
                    Ok(_) if !is_still => Err(anyhow::anyhow!(
                        "the server was stopped or changed meanwhile"
                    )),
                    found => found,
                };
                let found = match found {
                    Ok(Found::Speed(read, write)) => {
                        let vram = this.monitor.read(cx).memory().vram.filter(|_| is_here);
                        let speed = Speed {
                            read,
                            write,
                            vram_gib: vram.map(|(used, _)| used as f32),
                            settings,
                        };
                        this.set_config(this.config.clone().with_speed(name, speed.clone()), cx);
                        Ok(Some(speed))
                    }
                    Ok(Found::Skills(skills)) => {
                        this.set_config(this.config.clone().with_skills(name, skills), cx);
                        Ok(None)
                    }
                    Err(err) => Err(format!("The test did not finish: {err:#}")),
                };
                match found {
                    Ok(Some(speed)) if is_tuning => {
                        return this.on_tried(run.preset, Ok(speed), window, cx);
                    }
                    Err(why) if is_tuning => {
                        return this.on_tried(run.preset, Err(why), window, cx);
                    }
                    Err(why) => window.push_notification(Notification::error(why), cx),
                    Ok(_) => {}
                }
                this.end_test(cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn end_test(&mut self, cx: &mut Context<Self>) {
        self.end_tuning(cx);
        cx.notify();
    }

    pub(super) fn tests_section(&self, cx: &Context<Self>) -> Div {
        let preset = self.config.preset();
        let is_short = preset.context.0 < bench::CONTEXT;
        let speed: SharedString = match &preset.speed {
            Some(speed) if speed.settings == preset.settings_id() => figures(speed).into(),
            Some(speed) => format!("{}, with other settings", figures(speed)).into(),
            None if is_short => "The test needs a context of 16,384 tokens or more".into(),
            None => "A long prompt and a long answer, the same for every preset".into(),
        };
        let skills: SharedString = match &preset.skills {
            Some(skills) => {
                let mut about = skills.summary();
                if skills.settings != preset.settings_id() {
                    about.push_str(", with other settings");
                }
                if !skills.failed.is_empty() {
                    about = format!("{about}. {}", skills.reasons());
                }
                about.into()
            }
            None if is_short => "The test needs a context of 16,384 tokens or more".into(),
            None => "Whether it calls tools, writes JSON, edits files and finds facts as coding tools need it".into(),
        };
        let own = [
            ui::row(
                "Speed",
                Some(speed),
                self.test_button(What::Speed, is_short, cx),
            ),
            ui::row(
                "Coding",
                Some(skills),
                self.test_button(What::Skills, is_short, cx),
            ),
        ];
        let selected = self.config.selected;
        let others = self.config.presets.iter().enumerate();
        let others = others
            .filter(|(ix, _)| *ix != selected)
            .filter_map(|(_, preset)| other_row(preset));
        ui::section(
            "Tests",
            Some("While nothing else uses the card"),
            ui::card(
                own.into_iter()
                    .chain(self.tuning_rows(is_short, cx))
                    .chain(others),
            ),
        )
    }

    fn test_button(&self, what: What, is_short: bool, cx: &Context<Self>) -> Button {
        let runs = self.runs_selected(cx);
        let other_runs = !runs && self.shown_server().read(cx).launch().is_some();
        let (id, spoken) = match what {
            What::Skills => ("test-skills", "Test coding"),
            _ => ("test-speed", "Test speed"),
        };
        let own = self.test.run().filter(|run| run.what == what);
        let label: SharedString = match (&self.test, own) {
            (Test::Waiting(_), Some(_)) => "Starting…".into(),
            (_, Some(run)) if what == What::Skills => {
                format!("{} of {}…", run.done.load(Relaxed), trial::COUNT).into()
            }
            (_, Some(_)) => "Testing…".into(),
            _ if !self.test.is_none() => "Test".into(),
            _ if other_runs => "Switch and test".into(),
            _ if !runs => "Start and test".into(),
            _ => "Test".into(),
        };
        Button::new(id)
            .label(label)
            .accessibility_label(spoken)
            .outline()
            .small()
            .disabled(!self.test.is_none() || is_short)
            .on_click(cx.listener(move |this, _, window, cx| this.test(what, window, cx)))
    }
}

/// Another preset, if it was tested as it is now.
fn other_row(preset: &Preset) -> Option<AnyElement> {
    let now = preset.settings_id();
    let speed = preset.speed.as_ref().filter(|speed| speed.settings == now);
    let skills = preset.skills.as_ref();
    let skills = skills.filter(|skills| skills.settings == now);
    if speed.is_none() && skills.is_none() {
        return None;
    }
    let skills = skills.map(|skills| format!("Coding {}", skills.score()));
    let about: Vec<String> = speed.map(figures).into_iter().chain(skills).collect();
    let row = ui::row(preset.name.clone(), Some(about.join(" · ").into()), div());
    Some(row.into_any_element())
}

pub(super) fn figures(speed: &Speed) -> String {
    let vram = speed
        .vram_gib
        .map(|gib| format!(" · {gib:.1} GiB of video memory in use"))
        .unwrap_or_default();
    format!(
        "Writes {:.0} and reads {:.0} tokens/s{vram}",
        speed.write, speed.read
    )
}
