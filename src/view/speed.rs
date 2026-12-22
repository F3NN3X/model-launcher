//! Testing how fast a preset is, and showing the presets' speeds together.

use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _, button::Button, notification::Notification,
};
use gpui_kit::{AnyElement, AppContext as _, Context, Div, IntoElement, SharedString, Window, div};

use super::Launcher;
use crate::{
    bench::{self, Speed},
    preset::Preset,
    server::Status,
    ui,
};

#[derive(Default, PartialEq)]
pub(super) enum Test {
    #[default]
    None,
    /// For the preset of this name, once its server is ready.
    Waiting(String),
    Running(String),
}

impl Launcher {
    /// Test the selected preset, after starting it if need be.
    fn test_speed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.config.preset().name.clone();
        if self.runs_selected(cx) {
            self.test = Test::Waiting(name);
            self.go_on_with_test(window, cx);
        } else if self.start(window, cx) {
            self.test = Test::Waiting(name);
            cx.notify();
        }
    }

    fn runs_selected(&self, cx: &gpui_kit::App) -> bool {
        self.shown_server()
            .read(cx)
            .launch()
            .is_some_and(|running| running.same_server(&self.selected_launch()))
    }

    /// Begin the test that waits, or give it up if its server did not start.
    pub(super) fn go_on_with_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Test::Waiting(name) = &self.test else {
            return;
        };
        let name = name.clone();
        let preset = self.config.presets.iter().find(|p| p.name == name);
        let Some((preset, server)) = preset.and_then(|p| Some((p, self.server_of(p)?.read(cx))))
        else {
            self.test = Test::None;
            return;
        };
        match server.status() {
            // Asleep: the first request would also wait for the model.
            Status::Ready => {}
            Status::Starting(_) | Status::Stopping => return,
            Status::Asleep => {
                self.test = Test::None;
                let note = "The model is unloaded. Use it once, then test again.";
                return window.push_notification(Notification::warning(note), cx);
            }
            Status::Stopped | Status::Failed(_) => {
                self.test = Test::None;
                return;
            }
        }
        let launch = server.launch().filter(|launch| launch.preset == name);
        let Some(launch) = launch else {
            self.test = Test::None;
            return;
        };
        // Through the door, which also knows the way to servers elsewhere.
        let (url, settings) = (launch.public_url(), preset.settings_id());
        let is_here = launch.remote.is_none();
        let model = launch.model.id.clone();
        self.test = Test::Running(name.clone());
        cx.spawn_in(window, async move |this, cx| {
            let found = cx
                .background_spawn(async move { bench::run(&url, &model) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.test = Test::None;
                match found {
                    Ok((read, write)) => {
                        let vram = this.monitor.read(cx).memory().vram.filter(|_| is_here);
                        let speed = Speed {
                            read,
                            write,
                            vram_gib: vram.map(|(used, _)| used as f32),
                            settings,
                        };
                        this.set_config(this.config.clone().with_speed(&name, speed), cx);
                    }
                    Err(err) => {
                        let note = format!("The speed test did not finish: {err:#}");
                        window.push_notification(Notification::error(note), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn speed_section(&self, cx: &Context<Self>) -> Div {
        let preset = self.config.preset();
        let runs = self.runs_selected(cx);
        let other_runs = !runs && self.shown_server().read(cx).launch().is_some();
        let is_short = preset.context.0 < bench::CONTEXT;
        let (label, busy) = match &self.test {
            Test::None if other_runs => ("Switch and test", false),
            Test::None if !runs => ("Start and test", false),
            Test::None => ("Test speed", false),
            Test::Waiting(_) => ("Starting…", true),
            Test::Running(_) => ("Testing…", true),
        };
        let about: SharedString = match &preset.speed {
            Some(speed) if speed.settings == preset.settings_id() => figures(speed).into(),
            Some(speed) => format!("{}, with other settings", figures(speed)).into(),
            None if is_short => "The test needs a context of 16,384 tokens or more".into(),
            None => "A long prompt and a long answer, the same for every preset".into(),
        };
        let button = Button::new("test-speed")
            .label(label)
            .outline()
            .small()
            .disabled(busy || is_short)
            .on_click(cx.listener(|this, _, window, cx| this.test_speed(window, cx)));
        let own = ui::row("This preset", Some(about), button);
        let selected = self.config.selected;
        let others = self.config.presets.iter().enumerate();
        let others = others
            .filter(|(ix, _)| *ix != selected)
            .filter_map(|(_, preset)| other_row(preset));
        ui::section(
            "Speed",
            Some("Test while nothing else uses the card"),
            ui::card(std::iter::once(own).chain(others)),
        )
    }
}

/// Another preset, if it was tested as it is now.
fn other_row(preset: &Preset) -> Option<AnyElement> {
    let speed = preset
        .speed
        .as_ref()
        .filter(|speed| speed.settings == preset.settings_id())?;
    let row = ui::row(preset.name.clone(), Some(figures(speed).into()), div());
    Some(row.into_any_element())
}

fn figures(speed: &Speed) -> String {
    let vram = speed
        .vram_gib
        .map(|gib| format!(" · {gib:.1} GiB of video memory in use"))
        .unwrap_or_default();
    format!(
        "Writes {:.0} and reads {:.0} tokens/s{vram}",
        speed.write, speed.read
    )
}
