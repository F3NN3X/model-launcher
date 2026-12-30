//! The models on this computer: what they take, moving and deleting them, and
//! the downloads and moves under way.

use std::{
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    h_flex,
    input::Input,
    notification::Notification,
    progress::Progress,
    v_flex,
};
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{Launcher, Page, background::notify};
use crate::{
    engine::Engine,
    family,
    jobs::{Finished, Job, Jobs, State, Work, gib},
    packs::{self, Pack},
    preset::Preset,
    strata, system,
    transfer::{self, Control},
    ui,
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
        // Only those that are in use, to not fill the page with empty folders.
        let is_used = |engine: &Engine| {
            let mut files = self.packs.iter().chain(&self.tables);
            files.any(|pack| pack.engine == *engine) || self.has_engine(*engine)
        };
        let engines: Vec<_> = Engine::ALL
            .into_iter()
            .filter(is_used)
            .map(|engine| self.engine_section(engine, cx))
            .collect();
        v_flex()
            .gap(px(24.))
            .child(header)
            .children(self.jobs_section(cx))
            .children(self.orphans_section(cx))
            .child(self.folder_section(cx))
            .children(engines)
            .into_any_element()
    }

    /// The one folder for all models, and moving them there.
    pub(super) fn folder_section(&self, cx: &Context<Self>) -> Div {
        let input = &self.fields.models_folder;
        let about = match &self.config.models_folder {
            Some(_) => "With a subfolder for each engine. Leave it empty to not use one",
            None => "Holds a subfolder for each engine: basalt, ninfer, ninfer-all and llama.cpp",
        };
        let folder = ui::row(
            "One folder for all models",
            Some(about.into()),
            h_flex()
                .gap(px(8.))
                .child(
                    div()
                        .w(px(280.))
                        .child(Input::new(input).aria_label("Folder for all models")),
                )
                .child(
                    Button::new("browse-all-models")
                        .label("Browse…")
                        .accessibility_label("Browse for the folder for all models")
                        .outline()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.pick_folder(None, window, cx, |this, dir, window, cx| {
                                this.set_models_folder(&dir.to_string_lossy(), window, cx);
                            });
                        })),
                ),
        );
        let elsewhere = self.models_elsewhere(cx);
        let gather = (!elsewhere.is_empty()).then(|| {
            let bytes = elsewhere.iter().map(|pack| pack.bytes).sum();
            let title = match elsewhere.len() {
                1 => "1 file is in another folder".into(),
                n => format!("{n} files are in other folders"),
            };
            ui::row(
                title,
                Some(format!("{}. They work from there too", gib(bytes)).into()),
                Button::new("gather-models")
                    .label("Move them here")
                    .outline()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.gather_models(window, cx))),
            )
        });
        ui::section(
            "Folder",
            None,
            ui::card(std::iter::once(folder).chain(gather)),
        )
    }

    /// Use `text` as the folder for all models, or none if it is empty.
    pub(super) fn set_models_folder(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let all = (!text.is_empty()).then(|| PathBuf::from(text));
        if all.as_ref().is_some_and(|dir| !dir.is_absolute()) {
            let note = r"Give the whole path, such as D:\models.";
            window.push_notification(Notification::error(note), cx);
        } else if all != self.config.models_folder {
            self.set_config(self.config.clone().with_models_folder(all), cx);
            self.rescan(window, cx);
        }
        self.sync(false, window, cx);
    }

    /// With one folder for all, the files that are not in it yet.
    fn models_elsewhere(&self, cx: &App) -> Vec<&Pack> {
        if self.config.models_folder.is_none() {
            return Vec::new();
        }
        let jobs = self.jobs.read(cx);
        self.packs
            .iter()
            .chain(&self.tables)
            .filter(|p| can_move(p.engine))
            .filter(|p| p.dir != self.config.models_dir(p.engine) && !jobs.is_moving(&p.path()))
            .collect()
    }

    fn gather_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let packs: Vec<Pack> = self.models_elsewhere(cx).into_iter().cloned().collect();
        for pack in packs {
            let path = pack.path();
            if !self.is_in_use(&path, window, cx) {
                let dir = self.config.models_dir(pack.engine);
                self.jobs.update(cx, |jobs, cx| {
                    jobs.start(pack.engine, dir, Work::Move(path), cx)
                });
            }
        }
    }

    /// The downloads and moves under way, if there are any.
    pub(super) fn jobs_section(&self, cx: &Context<Self>) -> Option<Div> {
        let jobs = self.jobs.read(cx);
        let rows: Vec<_> = jobs
            .all()
            .iter()
            .map(|job| job_row(job, jobs.is_behind(job.id), cx))
            .collect();
        let fresh = self.fresh_rows(cx);
        if rows.is_empty() && fresh.is_empty() {
            return None;
        }
        let part = |title, rows: Vec<AnyElement>| {
            (!rows.is_empty()).then(|| ui::section(title, None, ui::card(rows)))
        };
        Some(
            v_flex()
                .gap(px(24.))
                .children(part("In progress", rows))
                .children(part("Ready to use", fresh)),
        )
    }

    /// The models that were just downloaded and have no preset yet.
    fn fresh_rows(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let runs = self.main_server().read(cx).launch().is_some();
        let packs = self.packs.iter().enumerate();
        packs
            .filter(|(_, pack)| self.fresh.contains(&(pack.engine, pack.file.clone())))
            .map(|(ix, pack)| {
                let name = packs::name(&pack.file).to_string();
                let button = |id: &'static str, label: &'static str, start: bool| {
                    let pack = pack.clone();
                    Button::new((id, ix))
                        .label(label)
                        .accessibility_label(format!("{label} for {name}"))
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.add_preset_for(&pack, window, cx);
                            if start {
                                this.start_or_ask(window, cx);
                            }
                        }))
                };
                let start = if runs {
                    "Create preset and switch"
                } else {
                    "Create preset and start"
                };
                let buttons = h_flex()
                    .gap(px(8.))
                    .child(button("fresh-preset", "Create preset", false).outline())
                    .child(button("fresh-start", start, true).primary());
                ui::row(
                    name.clone(),
                    Some("Downloaded, with no preset yet".into()),
                    buttons,
                )
            })
            .collect()
    }

    fn engine_section(&self, engine: Engine, cx: &Context<Self>) -> Div {
        let dir = self.config.models_dir(engine);
        let about = match system::free_disk_bytes(&dir) {
            Some(free) => format!("{} · {} free", dir.display(), gib(free)),
            None => format!("{} is on a drive that is not there", dir.display()),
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
            let what = if pack.is_adapter {
                "LoRA adapter"
            } else if packs::is_projector(&pack.file) {
                "image reader"
            } else if packs::is_draft(&pack.file) {
                "draft model"
            } else {
                "n-gram table"
            };
            about.push(match pack.is_adapter {
                true => format!("{what}, to choose under More settings of a preset"),
                false => format!("{what}, used by the models it fits"),
            });
        } else {
            about.push(match self.presets_of(pack).count() {
                0 => "no presets".into(),
                1 => "1 preset".into(),
                n => format!("{n} presets"),
            });
        }
        if family::traits(&pack.path()).is_some_and(|traits| traits.embeds()) {
            about.push("makes code searchable".into());
        }
        if pack.dir != self.config.models_dir(engine) {
            about.push(format!("in {}", pack.dir.display()));
        }
        let prepared = match engine {
            Engine::Relic => packs::prepared_bytes(&pack.path()),
            _ => 0,
        };
        if prepared > 0 {
            about.push(format!("{} more for the engine's copy", gib(prepared)));
        }
        let lacks_table = packs::needs_table(engine, &pack.file)
            && !self
                .tables
                .iter()
                .any(|t| t.engine == engine && packs::table_fits(&t.file, &pack.file));
        if lacks_table {
            about.push("needs an n-gram table to run".into());
        }

        let newer = self.model_updates.update_of(pack);
        if newer.is_some() {
            about.push("a newer version is on Hugging Face".into());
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
        let actions =
            h_flex()
                .gap(px(8.))
                .children(lacks_table.then(|| {
                    button("find-table", "Find table").on_click(cx.listener(
                        move |this, _, window, cx| this.find_in_hub(engine, "ngram", window, cx),
                    ))
                }))
                .children(newer.map(|wanted| {
                    let dir = pack.dir.clone();
                    let loads = self.jobs.read(cx).download_of(&wanted).is_some();
                    button("newer-model", "Update")
                        .disabled(busy || loads)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.download_into(engine, dir.clone(), wanted.clone(), cx)
                        }))
                }))
                .children((!pack.is_table()).then(|| {
                    let pack = pack.clone();
                    button("new-preset", "New preset").on_click(cx.listener(
                        move |this, _, window, cx| this.add_preset_for(&pack, window, cx),
                    ))
                }))
                .children(can_move(engine).then(|| {
                    let pack = pack.clone();
                    button("move", "Move…").on_click(cx.listener(move |this, _, window, cx| {
                        this.move_model(pack.clone(), window, cx)
                    }))
                }))
                .child(button("delete-model", "Delete").on_click({
                    let pack = pack.clone();
                    cx.listener(move |this, _, window, cx| {
                        this.confirm_delete_model(pack.clone(), window, cx)
                    })
                }));
        ui::row(name.clone(), Some(about.join(" · ").into()), actions)
    }

    /// The presets that run `pack`.
    fn presets_of(&self, pack: &Pack) -> impl Iterator<Item = &Preset> {
        self.config
            .presets
            .iter()
            .filter(|p| p.engine == pack.engine && p.model == pack.file)
    }

    pub(super) fn add_preset_for(
        &mut self,
        pack: &Pack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preset = Preset {
            name: packs::name(&pack.file).into(),
            ..self.with_pack(Preset::default(), pack, cx)
        };
        self.fresh.retain(|(_, file)| *file != pack.file);
        // The one that a new user starts with has no model, and is only in the way.
        let config = self.config.clone();
        let config = match &config.presets[..] {
            [only] if only.model.is_empty() => config.with_preset(|_| preset),
            _ => config.with_added(preset),
        };
        self.replace_presets(config, window, cx);
    }

    /// Say so if the running server has the file open.
    fn is_in_use(&self, path: &Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let in_use = self
            .servers
            .running(cx)
            .iter()
            .any(|(_, launch)| launch.args.iter().any(|arg| Path::new(arg) == path));
        if in_use {
            let note = "A running server uses this file. Stop it first.";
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
        let presets = self.presets_left_without(&pack);
        // Strata's files are in several folders, and some may be shared.
        let (what, bytes) = match pack.engine {
            Engine::Strata => (
                format!("What no other model in {} uses", pack.dir.display()),
                strata::own_files(&pack.path()).1,
            ),
            _ => (pack.path().display().to_string(), pack.bytes),
        };
        let mut about = format!(
            "{what} is deleted for good, not moved to the Recycle Bin. This frees {}.",
            gib(bytes)
        );
        about.push_str(match presets.len() {
            0 => "",
            1 => " The model belongs to this preset, which is deleted with it:",
            _ => " The model belongs to these presets, which are deleted with it:",
        });
        if self.is_only_table(&pack) {
            about.push_str(" Models that need this n-gram table stop working.");
        }
        let ok = match presets.len() {
            0 => "Delete".into(),
            1 => "Delete model and preset".into(),
            n => format!("Delete model and {n} presets"),
        };
        let title = format!("Delete “{}”?", packs::name(&pack.file));
        let delete = move |view: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            view.delete_model(&pack, window, cx);
        };
        self.confirm(title, about, presets, ok, delete, window, cx);
    }

    /// Ask before deleting something, with the presets that go too.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn confirm(
        &self,
        title: String,
        about: String,
        presets: Vec<Preset>,
        ok: String,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.entity();
        let then = Rc::new(then);
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (view, then) = (view.clone(), then.clone());
            let list =
                v_flex()
                    .gap(px(12.))
                    .child(about.clone())
                    .children((!presets.is_empty()).then(|| {
                        v_flex()
                            .id("presets-to-delete")
                            .max_h(px(260.))
                            .overflow_y_scroll()
                            .child(ui::card(presets.iter().map(preset_row)))
                    }));
            alert
                .width(px(480.))
                .title(title.clone())
                .description(list)
                .show_cancel(true)
                .ok_text(ok.clone())
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    view.update(cx, |view, cx| then(view, window, cx));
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
        let presets = self.presets_left_without(pack);
        // The first part goes first: while it is in use, none is deleted.
        let deleted = match pack.engine {
            Engine::Strata => strata::delete(&path),
            _ => packs::files_of(&path)
                .iter()
                .try_for_each(fs::remove_file)
                .map_err(Into::into),
        };
        match deleted {
            Ok(()) => {
                // The copy that strata-relic made of it.
                if pack.engine == Engine::Relic {
                    let _ = fs::remove_dir_all(packs::prepared(&path));
                }
                self.delete_presets(&presets, window, cx)
            }
            Err(err) => {
                let note = format!("{} was not deleted: {err:#}", path.display());
                window.push_notification(Notification::error(note), cx);
            }
        }
        self.forget_empty_folder(pack.engine, &pack.dir, cx);
        self.rescan(window, cx);
        cx.notify();
    }

    fn delete_presets(&mut self, gone: &[Preset], window: &mut Window, cx: &mut Context<Self>) {
        let config = self.config.clone().without_presets(|p| gone.contains(p));
        self.set_config(config, cx);
        self.sync(true, window, cx);
    }

    /// The presets that have no model once `pack` is deleted: none, if another
    /// folder has the same file.
    fn presets_left_without(&self, pack: &Pack) -> Vec<Preset> {
        let same = |p: &&Pack| p.engine == pack.engine && p.file == pack.file;
        if self.packs.iter().filter(same).count() > 1 {
            return Vec::new();
        }
        self.presets_of(pack).cloned().collect()
    }

    /// Whether `pack` is an n-gram table that some model here has no other for.
    fn is_only_table(&self, pack: &Pack) -> bool {
        let fits = |table: &Pack, model: &Pack| {
            table.engine == model.engine && packs::table_fits(&table.file, &model.file)
        };
        self.packs.iter().any(|model| {
            packs::needs_table(model.engine, &model.file)
                && fits(pack, model)
                && self.tables.iter().filter(|t| fits(t, model)).count() == 1
        })
    }

    pub(super) fn has_model(&self, preset: &Preset) -> bool {
        // Only the other server knows.
        preset.engine == Engine::Other
            || self
                .packs
                .iter()
                .any(|p| p.engine == preset.engine && p.file == preset.model)
    }

    /// The presets whose model is gone. Not those of an engine with a folder
    /// that is not there now, such as on a drive that is unplugged.
    fn orphans(&self) -> Vec<Preset> {
        let all_there = Engine::ALL.map(|engine| {
            let dirs = self.config.model_dirs(engine);
            (engine, dirs.iter().all(|dir| dir.is_dir()))
        });
        self.config
            .presets
            .iter()
            .filter(|p| !p.model.is_empty() && !self.has_model(p))
            .filter(|p| all_there.contains(&(p.engine, true)))
            .cloned()
            .collect()
    }

    /// The presets to clean up, if there are any.
    fn orphans_section(&self, cx: &Context<Self>) -> Option<Div> {
        let orphans = self.orphans();
        let title = match orphans.len() {
            0 => return None,
            1 => "1 preset has lost its model".into(),
            n => format!("{n} presets have lost their model"),
        };
        let names: Vec<_> = orphans.iter().map(|p| p.name.as_str()).collect();
        let row = ui::row(
            title,
            Some(names.join(", ").into()),
            Button::new("delete-orphans")
                .label("Clean up…")
                .accessibility_label("Clean up presets without a model")
                .outline()
                .small()
                .on_click(cx.listener(|this, _, window, cx| this.confirm_clean_up(window, cx))),
        );
        Some(ui::section("Presets", None, ui::card([row])))
    }

    fn confirm_clean_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let gone = self.orphans();
        let (title, ok) = match gone.len() {
            1 => ("Delete this preset?".into(), "Delete preset".into()),
            n => (
                format!("Delete these {n} presets?"),
                format!("Delete {n} presets"),
            ),
        };
        let about = "Their model files are no longer in the models folders.".into();
        let presets = gone.clone();
        let delete = move |view: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            view.delete_presets(&gone, window, cx);
        };
        self.confirm(title, about, presets, ok, delete, window, cx);
    }

    /// Stop looking in a folder that models were moved to once none are left.
    fn forget_empty_folder(&mut self, engine: Engine, dir: &Path, cx: &mut Context<Self>) {
        if dir.is_dir() && !packs::in_use(engine, dir) {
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
            Work::Download(_) | Work::Fetch { .. } | Work::Install { .. } => None,
        } {
            let own = self.config.models_dir(done.engine);
            if done.engine == Engine::Basalt && done.dir == own {
                // Its token totals come along; without any there is nothing to do.
                let totals = from.join(packs::totals_file(&done.file));
                let _ = transfer::relocate(&totals, &own, &Control::default());
            }
            self.forget_empty_folder(done.engine, from, cx);
        }
        self.rescan(window, cx);
        match &done.work {
            Work::Install { version, .. } => {
                self.on_engine_installed(done.engine, version, window, cx)
            }
            Work::Download(wanted) => {
                self.on_model_downloaded(done.engine, wanted.clone(), cx);
                let used = |p: &Preset| p.engine == done.engine && p.model == done.file;
                if !packs::is_table(&done.file) && !self.config.presets.iter().any(used) {
                    self.fresh.push((done.engine, done.file.clone()));
                }
            }
            Work::Fetch { .. } => self.fresh.push((done.engine, done.file.clone())),
            Work::Move(_) => {}
        }
        let name = work_name(&done.work, &done.file);
        let what = match done.work {
            Work::Install { .. } => format!("{name} is installed and used from the next start"),
            Work::Download(_) | Work::Fetch { .. } => format!("{name} is downloaded"),
            Work::Move(_) => format!("{name} is now in {}", done.dir.display()),
        };
        if window.is_window_active() {
            window.push_notification(Notification::success(what), cx);
        } else {
            let page = match done.work {
                Work::Install { .. } => "It is on the Engines page.",
                _ => "It is on the Models page.",
            };
            notify("job", what, page, cx);
        }
    }
}

/// Strata notes where the files of a model are, in more places than one.
fn can_move(engine: Engine) -> bool {
    engine != Engine::Strata
}

/// A preset in the list of those to delete.
fn preset_row(preset: &Preset) -> AnyElement {
    ui::row(
        preset.name.clone(),
        Some(preset.summary().into()),
        ui::engine_tag(preset.engine),
    )
}

fn job_row(job: &Job, is_behind: bool, cx: &Context<Launcher>) -> AnyElement {
    let id = job.id;
    let is_move = matches!(job.work, Work::Move(_));
    let name = work_name(&job.work, &job.file).to_string();
    let button = |key: &'static str, label: &'static str| {
        Button::new((key, id))
            .label(label)
            .accessibility_label(format!("{label} {name}"))
            .outline()
            .small()
    };
    let stop = if is_move { "Cancel" } else { "Pause" };
    let is_download = job.is_download();
    let buttons = if job.state == State::Waiting && is_download {
        let first = is_behind.then(|| {
            button("first-job", "Load next").on_click(cx.listener(move |this, _, _, cx| {
                this.jobs.update(cx, |jobs, cx| jobs.put_first(id, cx))
            }))
        });
        let pause =
            button("stop-job", stop).on_click(cx.listener(move |this, _, _, cx| {
                this.jobs.update(cx, |jobs, cx| jobs.stop(id, cx))
            }));
        first.into_iter().chain([pause]).collect()
    } else if job.state == State::Waiting {
        vec![
            button("drop-job", "Cancel").on_click(cx.listener(move |this, _, _, cx| {
                // Only a download leaves files that could fail to be deleted.
                let _ = this.jobs.update(cx, |jobs, cx| jobs.discard(id, cx));
            })),
        ]
    } else if job.is_active() {
        vec![
            button("stop-job", stop)
                .disabled(job.state == State::Stopping || job.is_setting_up())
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

/// An engine's name is not a file's, whose end would be cut off.
fn work_name<'a>(work: &Work, file: &'a str) -> &'a str {
    match work {
        Work::Install { .. } => file,
        _ => packs::name(file),
    }
}

fn progress_text(job: &Job) -> String {
    let amount = format!("{} of {}", gib(job.done()), gib(job.bytes));
    match &job.state {
        State::Failed(why) => why.clone(),
        State::Waiting => format!("Waiting for its turn · {}", gib(job.bytes)),
        State::Paused => format!("Paused · {amount}"),
        State::Stopping => format!("Stopping · {amount}"),
        State::Running if job.is_setting_up() => "Unpacking and setting up".into(),
        State::Running if job.is_checking() => "Checking that it arrived intact".into(),
        State::Running => {
            let verb = match job.work {
                // Not all that Strata does is downloading.
                Work::Fetch { .. } if !job.note().is_empty() => {
                    return format!("{} · {amount}", job.note());
                }
                Work::Download(_) | Work::Fetch { .. } | Work::Install { .. } => "Downloading",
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
