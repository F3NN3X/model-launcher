//! The models on this computer: what they take, moving and deleting them, and
//! the downloads and moves under way.

use std::{fs, path::Path};

use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariant},
    h_flex,
    notification::Notification,
    progress::Progress,
    v_flex,
};
use gpui_kit::{
    AnyElement, Context, Div, Entity, IntoElement, ParentElement as _, SharedString, Styled as _,
    Window, div, px,
};

use super::{Launcher, Page, background::notify};
use crate::{
    engine::Engine,
    jobs::{Finished, Job, Jobs, State, Work, gib},
    packs::{self, Pack},
    preset::Preset,
    system, ui,
};

impl Launcher {
    pub(super) fn models_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let header = ui::page_header(
            "Models",
            "The model files on this computer",
            Button::new("open-hub")
                .label("Get models…")
                .accessibility_label("Get models from Hugging Face")
                .outline()
                .small()
                .on_click(cx.listener(|this, _, _, cx| this.show(Page::Hub, cx))),
        );
        let engines: Vec<_> = Engine::ALL
            .into_iter()
            .map(|engine| self.engine_section(engine, cx))
            .collect();
        v_flex()
            .gap(px(24.))
            .child(header)
            .children(self.jobs_section(cx))
            .children(engines)
            .into_any_element()
    }

    /// The downloads and moves under way, if there are any.
    pub(super) fn jobs_section(&self, cx: &Context<Self>) -> Option<Div> {
        let jobs = self.jobs.read(cx).all();
        if jobs.is_empty() {
            return None;
        }
        let rows: Vec<_> = jobs.iter().map(|job| job_row(job, cx)).collect();
        Some(ui::section("In progress", None, ui::card(rows)))
    }

    fn engine_section(&self, engine: Engine, cx: &Context<Self>) -> Div {
        let dir = self.config.models_dir(engine);
        let about = match system::free_disk_bytes(&dir) {
            Some(free) => format!("{} · {} free", dir.display(), gib(free)),
            None => format!("{} does not exist yet", dir.display()),
        };
        let folder = ui::row(
            "Folder",
            Some(about.into()),
            Button::new(("open-folder", engine as usize))
                .label("Open")
                .accessibility_label(format!("Open the {} models folder", engine.name()))
                .outline()
                .small()
                .disabled(!dir.is_dir())
                .on_click(move |_, _, cx| cx.open_with_system(&dir)),
        );
        let rows: Vec<_> = self
            .packs
            .iter()
            .chain(&self.tables)
            .enumerate()
            .filter(|(_, pack)| pack.engine == engine)
            .map(|(ix, pack)| self.model_row(ix, pack, cx))
            .collect();
        ui::section(
            engine.name(),
            None,
            ui::card(std::iter::once(folder).chain(rows)),
        )
    }

    fn model_row(&self, ix: usize, pack: &Pack, cx: &Context<Self>) -> AnyElement {
        let engine = pack.engine;
        let name = packs::name(&pack.file).to_string();
        let mut about = vec![gib(pack.bytes)];
        if pack.is_table() {
            about.push("n-gram table, used by the models it fits".into());
        } else {
            about.push(match self.presets_of(pack).len() {
                0 => "no presets".into(),
                1 => "1 preset".into(),
                n => format!("{n} presets"),
            });
        }
        if pack.dir != self.config.models_dir(engine) {
            about.push(format!("in {}", pack.dir.display()));
        }
        let lacks_table = packs::needs_table(engine, &pack.file)
            && !self
                .tables
                .iter()
                .any(|t| t.engine == engine && packs::table_fits(&t.file, &pack.file));
        if lacks_table {
            about.push("needs an n-gram table to run".into());
        }

        let busy = self.jobs.read(cx).is_moving(&pack.path());
        let button = |id: &'static str, label: &'static str| {
            Button::new((id, ix))
                .label(label)
                .accessibility_label(format!("{label} {name}"))
                .outline()
                .small()
                .disabled(busy)
        };
        let actions = h_flex()
            .gap(px(8.))
            .children(lacks_table.then(|| {
                button("find-table", "Find table").on_click(cx.listener(
                    move |this, _, window, cx| this.find_in_hub(engine, "ngram", window, cx),
                ))
            }))
            .children((!pack.is_table()).then(|| {
                let pack = pack.clone();
                button("new-preset", "New preset").on_click(
                    cx.listener(move |this, _, window, cx| this.add_preset_for(&pack, window, cx)),
                )
            }))
            .child(button("move", "Move…").on_click({
                let pack = pack.clone();
                cx.listener(move |this, _, window, cx| this.move_model(pack.clone(), window, cx))
            }))
            .child(button("delete-model", "Delete").on_click({
                let pack = pack.clone();
                cx.listener(move |this, _, window, cx| {
                    this.confirm_delete_model(pack.clone(), window, cx)
                })
            }));
        ui::row(name.clone(), Some(about.join(" · ").into()), actions)
    }

    /// The names of the presets that run `pack`.
    fn presets_of(&self, pack: &Pack) -> Vec<&str> {
        self.config
            .presets
            .iter()
            .filter(|p| p.engine == pack.engine && p.model == pack.file)
            .map(|p| p.name.as_str())
            .collect()
    }

    fn add_preset_for(&mut self, pack: &Pack, window: &mut Window, cx: &mut Context<Self>) {
        let preset = Preset {
            name: packs::name(&pack.file).into(),
            ..Preset::default().with_model(pack.engine, pack.file.clone())
        };
        self.replace_presets(self.config.clone().with_added(preset), window, cx);
    }

    /// Say so if the running server has the file open.
    fn is_in_use(&self, path: &Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let in_use = self
            .server
            .read(cx)
            .launch()
            .is_some_and(|launch| launch.args.iter().any(|arg| Path::new(arg) == path));
        if in_use {
            let note = "The running server uses this file. Stop the server first.";
            window.push_notification(Notification::error(note), cx);
        }
        in_use
    }

    fn move_model(&mut self, pack: Pack, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_in_use(&pack.path(), window, cx) {
            return;
        }
        let button = Some("Move here".into());
        self.pick_folder(button, window, cx, move |this, dir, window, cx| {
            // The server may have been started while the dialog was open.
            let path = pack.path();
            if dir == pack.dir || this.is_in_use(&path, window, cx) {
                return;
            }
            // Known from the start, so what a crash leaves there is found.
            let config = this.config.clone();
            this.set_config(config.with_model_folder(pack.engine, dir.clone()), cx);
            this.jobs.update(cx, |jobs, cx| {
                jobs.start(pack.engine, dir, Work::Move(path), cx)
            });
        });
    }

    fn confirm_delete_model(&mut self, pack: Pack, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_in_use(&pack.path(), window, cx) {
            return;
        }
        let title = SharedString::from(format!("Delete “{}”?", packs::name(&pack.file)));
        let presets = self.presets_of(&pack);
        let affected = match presets.len() {
            0 => String::new(),
            _ => format!(" Presets that stop working: {}.", presets.join(", ")),
        };
        let description = SharedString::from(format!(
            "{} is deleted for good, not moved to the Recycle Bin. This frees {}.{affected}",
            pack.path().display(),
            gib(pack.bytes)
        ));
        let view = cx.entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (view, pack) = (view.clone(), pack.clone());
            alert
                .title(title.clone())
                .description(description.clone())
                .show_cancel(true)
                .ok_text("Delete")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    view.update(cx, |view, cx| view.delete_model(&pack, window, cx));
                    true
                })
        });
    }

    fn delete_model(&mut self, pack: &Pack, window: &mut Window, cx: &mut Context<Self>) {
        let path = pack.path();
        // Another way, such as the tray, may have started the server since.
        if self.is_in_use(&path, window, cx) || self.jobs.read(cx).is_moving(&path) {
            return;
        }
        if let Err(err) = fs::remove_file(&path) {
            let note = format!("{} was not deleted: {err}", path.display());
            window.push_notification(Notification::error(note), cx);
        }
        self.forget_empty_folder(pack.engine, &pack.dir, cx);
        self.rescan(window, cx);
        cx.notify();
    }

    /// Stop looking in a folder that models were moved to once none are left.
    fn forget_empty_folder(&mut self, engine: Engine, dir: &Path, cx: &mut Context<Self>) {
        if dir.is_dir() && packs::scan(engine, dir).is_empty() {
            self.set_config(self.config.clone().without_model_folder(engine, dir), cx);
        }
    }

    pub(super) fn on_job_finished(
        &mut self,
        _: &Entity<Jobs>,
        done: &Finished,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(from) = match &done.work {
            Work::Move(from) => from.parent(),
            Work::Download(_) => None,
        } {
            self.forget_empty_folder(done.engine, from, cx);
        }
        self.rescan(window, cx);
        let name = packs::name(&done.file);
        let what = match done.work {
            Work::Download(_) => format!("{name} is downloaded"),
            Work::Move(_) => format!("{name} is now in {}", done.dir.display()),
        };
        if window.is_window_active() {
            window.push_notification(Notification::success(what), cx);
        } else {
            notify("job", what, "It is on the Models page.", cx);
        }
    }
}

fn job_row(job: &Job, cx: &Context<Launcher>) -> AnyElement {
    let id = job.id;
    let is_move = matches!(job.work, Work::Move(_));
    let name = packs::name(&job.file).to_string();
    let button = |key: &'static str, label: &'static str| {
        Button::new((key, id))
            .label(label)
            .accessibility_label(format!("{label} {name}"))
            .outline()
            .small()
    };
    let stop = if is_move { "Cancel" } else { "Pause" };
    let buttons = if job.is_active() {
        vec![
            button("stop-job", stop)
                .disabled(job.state == State::Stopping)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.jobs.update(cx, |jobs, cx| jobs.stop(id, cx))
                })),
        ]
    } else {
        let again = if job.state == State::Paused {
            "Resume"
        } else {
            "Try again"
        };
        let drop = if is_move { "Dismiss" } else { "Discard" };
        vec![
            button("resume-job", again).on_click(cx.listener(move |this, _, _, cx| {
                this.jobs.update(cx, |jobs, cx| jobs.resume(id, cx))
            })),
            button("discard-job", drop).on_click(cx.listener(move |this, _, window, cx| {
                let discarded = this.jobs.update(cx, |jobs, cx| jobs.discard(id, cx));
                if let Err(err) = discarded {
                    window.push_notification(Notification::error(format!("{err:#}")), cx);
                }
            })),
        ]
    };
    let percent = 100. * job.done() as f64 / job.bytes.max(1) as f64;
    v_flex()
        .child(ui::row(
            name.clone(),
            Some(progress_text(job).into()),
            h_flex().gap(px(8.)).children(buttons),
        ))
        .child(
            div().px(px(16.)).pb(px(12.)).child(
                Progress::new(("job-progress", id))
                    .accessibility_label(format!("Progress of {name}"))
                    .value(percent as f32),
            ),
        )
        .into_any_element()
}

fn progress_text(job: &Job) -> String {
    let amount = format!("{} of {}", gib(job.done()), gib(job.bytes));
    match &job.state {
        State::Failed(why) => why.clone(),
        State::Paused => format!("Paused · {amount}"),
        State::Stopping => format!("Stopping · {amount}"),
        State::Running if job.is_checking() => "Checking that it arrived intact".into(),
        State::Running => {
            let verb = match job.work {
                Work::Download(_) => "Downloading",
                Work::Move(_) => "Moving",
            };
            let speed = job
                .speed
                .map(|speed| format!(" · {:.0} MB/s", speed / 1e6))
                .unwrap_or_default();
            let left = job.seconds_left().map(time_left).unwrap_or_default();
            format!("{verb} · {amount}{speed}{left}")
        }
    }
}

fn time_left(seconds: u64) -> String {
    match seconds {
        0..60 => " · less than a minute left".into(),
        60..3600 => format!(" · {} min left", seconds.div_ceil(60)),
        _ => format!(" · {} h {} min left", seconds / 3600, seconds % 3600 / 60),
    }
}
