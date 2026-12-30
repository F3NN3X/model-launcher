//! Finding models on Hugging Face and downloading them.

use std::{
    path::PathBuf,
    time::{Duration, SystemTime},
};

use gpui_kit::component::{
    Disableable as _, IndexPath, Selectable as _, Sizable as _,
    button::Button,
    h_flex,
    input::{Input, InputEvent, InputState},
    select::{Select, SelectEvent, SelectState},
    v_flex,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, ParentElement as _, SharedString,
    Styled as _, Subscription, Task, Window, div, prelude::FluentBuilder as _, px,
};

use super::{
    Launcher, Page,
    form::Options,
    hub_fit::{self, Sizes},
};
use crate::{
    engine::Engine,
    hub::{self, Ability, Filter, Hardware, Pick, Repo, Sort},
    jobs::{SPARE_BYTES, State, Work, gib},
    packs, system,
    transfer::Wanted,
    ui,
};

/// How long to wait for more letters before asking Hugging Face.
const TYPING: Duration = Duration::from_millis(400);
/// Rows shown at first, and added by "Show more".
const ROWS: usize = 50;

/// Something asked of Hugging Face.
pub(super) enum Answer<T> {
    Waiting,
    Here(T),
    Failed(SharedString),
}

pub(super) struct Hub {
    pub engine: Engine,
    sort: Sort,
    pub filter: Filter,
    text: Entity<InputState>,
    sort_field: Entity<Options>,
    kind_field: Entity<Options>,
    ability_field: Entity<Options>,
    added_field: Entity<Options>,
    hardware_field: Entity<Options>,
    pub sizes: Sizes,
    /// What the results are for, to not ask the same again.
    asked: Option<(Engine, Sort, bool, String)>,
    pub repos: Answer<Vec<Repo>>,
    /// How many of them to show.
    pub rows: usize,
    /// The repository whose files are shown.
    open: Option<(String, Answer<Vec<Wanted>>)>,
    /// Dropping one drops its answer, so an old one never replaces a newer.
    search: Option<Task<()>>,
    listing: Option<Task<()>>,
}

impl Hub {
    pub fn new(window: &mut Window, cx: &mut Context<Launcher>) -> (Self, Vec<Subscription>) {
        let text = cx.new(|cx| InputState::new(window, cx).placeholder("Search by name"));
        let mut subs =
            vec![
                cx.subscribe(&text, |this: &mut Launcher, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.hub.rows = ROWS;
                        this.search_hub(cx);
                        this.read_sizes(cx);
                        cx.notify();
                    }
                }),
            ];
        let (sort, filter) = (Sort::Trending, Filter::default());
        let hub = Self {
            engine: Engine::Basalt,
            sort,
            filter,
            text,
            sort_field: pick(sort, |hub, sort| hub.sort = sort, &mut subs, window, cx),
            kind_field: pick(
                filter.kind,
                |hub, kind| hub.filter.kind = kind,
                &mut subs,
                window,
                cx,
            ),
            ability_field: pick(
                filter.ability,
                |hub, ability| hub.filter.ability = ability,
                &mut subs,
                window,
                cx,
            ),
            added_field: pick(
                filter.added,
                |hub, added| hub.filter.added = added,
                &mut subs,
                window,
                cx,
            ),
            hardware_field: pick(
                filter.hardware,
                |hub, hardware| hub.filter.hardware = hardware,
                &mut subs,
                window,
                cx,
            ),
            sizes: Sizes::load(),
            asked: None,
            repos: Answer::Waiting,
            rows: ROWS,
            open: None,
            search: None,
            listing: None,
        };
        (hub, subs)
    }
}

/// A list to pick one of `T` from.
fn pick<T: Pick>(
    now: T,
    apply: fn(&mut Hub, T),
    subs: &mut Vec<Subscription>,
    window: &mut Window,
    cx: &mut Context<Launcher>,
) -> Entity<Options> {
    let labels: Vec<SharedString> = T::ALL.iter().map(|choice| choice.label().into()).collect();
    let ix = T::ALL.iter().position(|choice| *choice == now);
    let state = cx.new(|cx| SelectState::new(labels, ix.map(IndexPath::new), window, cx));
    subs.push(cx.subscribe(
        &state,
        move |this, state, _: &SelectEvent<Vec<SharedString>>, cx| {
            let ix = state.read(cx).selected_index(cx).map(|ix| ix.row);
            if let Some(choice) = ix.and_then(|ix| T::ALL.get(ix)) {
                apply(&mut this.hub, *choice);
                this.hub.rows = ROWS;
                this.search_hub(cx);
                this.read_sizes(cx);
                cx.notify();
            }
        },
    ));
    state
}

impl Launcher {
    /// Show the models for `engine` whose names hold `text`, and no filters.
    pub(super) fn find_in_hub(
        &mut self,
        engine: Engine,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hub.engine = engine;
        self.hub.filter = Filter::default();
        for field in [
            &self.hub.kind_field,
            &self.hub.ability_field,
            &self.hub.added_field,
            &self.hub.hardware_field,
        ] {
            // Every list starts with the choice that hides nothing.
            field.update(cx, |state, cx| {
                state.set_selected_index(Some(IndexPath::new(0)), window, cx)
            });
        }
        self.hub
            .text
            .update(cx, |state, cx| state.set_value(text.into(), window, cx));
        self.show(Page::Hub, cx);
    }

    /// Ask for what the page is set to, unless its results are here already.
    pub(super) fn search_hub(&mut self, cx: &mut Context<Self>) {
        let (engine, sort) = (self.hub.engine, self.hub.sort);
        if engine == Engine::Strata {
            return self.list_strata(cx);
        }
        // The others are all here, and the page looks through them itself.
        let text = match engine {
            Engine::LlamaCpp => self.hub.text.read(cx).value().trim().to_string(),
            _ => String::new(),
        };
        let embeds = engine == Engine::LlamaCpp && self.hub.filter.ability == Ability::Embeds;
        let asked = Some((engine, sort, embeds, text.clone()));
        if self.hub.asked == asked && !matches!(self.hub.repos, Answer::Failed(_)) {
            return;
        }
        self.hub.asked = asked;
        self.hub.repos = Answer::Waiting;
        self.hub.open = None;
        self.hub.rows = ROWS;
        self.hub.search = Some(cx.spawn(async move |this, cx| {
            if !text.is_empty() {
                // More letters may follow, which drop this.
                cx.background_executor().timer(TYPING).await;
            }
            let found = cx
                .background_spawn(async move { hub::list(engine, sort, embeds, &text) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.hub.repos = answer(found);
                this.read_sizes(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Show or hide the files of `repo`.
    fn toggle_repo(&mut self, repo: Repo, cx: &mut Context<Self>) {
        let id = repo.id.clone();
        if self.hub.open.as_ref().is_some_and(|(open, _)| *open == id) {
            self.hub.open = None;
            return cx.notify();
        }
        let engine = self.hub.engine;
        if let Some(files) = self.hub.sizes.files(engine, &repo) {
            self.hub.open = Some((id, Answer::Here(files.clone())));
            return cx.notify();
        }
        self.hub.open = Some((id.clone(), Answer::Waiting));
        self.hub.listing = Some(cx.spawn(async move |this, cx| {
            let asked = id.clone();
            let files = cx
                .background_spawn(async move { hub::files(engine, &asked) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(files) = &files {
                    this.hub.sizes.insert(engine, &repo, files.clone());
                    this.learn_origins(engine, files);
                }
                this.hub.open = Some((id, answer(files)));
                this.read_formats(cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Whether nothing was asked yet.
    pub(super) fn is_hub_new(&self) -> bool {
        self.hub.asked.is_none()
    }

    /// Ask again, as another token may give other answers.
    pub(super) fn forget_hub(&mut self) {
        self.hub.asked = None;
    }

    fn download(&mut self, wanted: Wanted, cx: &mut Context<Self>) {
        let engine = self.hub.engine;
        let old = self.packs.iter().chain(&self.tables);
        let old = old
            .filter(|pack| wanted.replaces && pack.engine == engine)
            .find(|pack| pack.file == wanted.file);
        let dir = old.map_or_else(|| self.config.models_dir(engine), |pack| pack.dir.clone());
        let reader = self.image_reader_for(&wanted);
        self.download_into(engine, dir.clone(), wanted, cx);
        if let Some(reader) = reader {
            self.download_into(engine, dir, reader, cx);
        }
    }

    /// The file that lets llama.cpp's model `wanted` read images, if its
    /// repository has one and there is none here.
    fn image_reader_for(&self, wanted: &Wanted) -> Option<Wanted> {
        let is_model = self.hub.engine == Engine::LlamaCpp && !packs::is_table(&wanted.file);
        let has_one = self.tables.iter().any(|t| {
            t.engine == Engine::LlamaCpp
                && packs::is_projector(&t.file)
                && packs::table_fits(&t.file, &wanted.file)
        });
        if !is_model || has_one {
            return None;
        }
        let files = self.hub.sizes.of_repo(Engine::LlamaCpp, &wanted.repo)?;
        let readers = files
            .iter()
            .filter(|file| packs::is_projector(&file.file))
            .filter(|file| packs::table_fits(&file.file, &wanted.file));
        // The usual format, which every card reads, if there are several.
        readers
            .max_by_key(|file| {
                let name = file.file.to_lowercase();
                name.contains("f16") && !name.contains("bf16")
            })
            .cloned()
    }

    pub(super) fn download_into(
        &mut self,
        engine: Engine,
        dir: PathBuf,
        wanted: Wanted,
        cx: &mut Context<Self>,
    ) {
        self.jobs.update(cx, |jobs, cx| {
            if jobs.download_of(&wanted).is_none() {
                jobs.start(engine, dir, Work::Download(wanted), cx);
            }
        });
    }

    pub(super) fn hub_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let engine = self.hub.engine;
        let header = ui::page_header(
            "Get models",
            format!(
                "{}, into {}",
                match engine {
                    Engine::Strata => "From Strata's own list",
                    _ => "From Hugging Face",
                },
                self.config.models_dir(engine).display()
            ),
            Button::new("back-to-models")
                .label("Back to models")
                .outline()
                .small()
                .on_click(cx.listener(|this, _, _, cx| this.show(Page::Models, cx))),
        );
        let engines = Engine::ALL.map(|choice| {
            Button::new(("hub-engine", choice as usize))
                .label(choice.name())
                .accessibility_label(format!("Models for {}", choice.name()))
                .outline()
                .toggled(choice == engine)
                .selected(choice == engine)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.hub.engine = choice;
                    this.search_hub(cx);
                }))
        });
        let field = |state: &Entity<Options>, label: &'static str, width: f32| {
            div()
                .w(px(width))
                .child(Select::new(state).accessibility_label(label))
        };
        // Never hidden while they hide something.
        let is_filtered = Filter {
            hardware: Filter::default().hardware,
            ..self.hub.filter
        } != Filter::default();
        let has_more = is_filtered || self.open_parts.contains("filters");
        let bar = v_flex()
            .gap(px(8.))
            .child(
                h_flex()
                    .gap(px(16.))
                    .child(h_flex().flex_none().gap(px(8.)).children(engines))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.hub.text).aria_label("Search by name")),
                    ),
            )
            .children((engine != Engine::Strata).then(|| {
                h_flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(field(&self.hub.sort_field, "Order", 215.))
                    .child(field(&self.hub.hardware_field, "Hardware", 180.))
                    .when(has_more, |el| {
                        el.child(field(&self.hub.kind_field, "Kind", 145.))
                            .child(field(&self.hub.ability_field, "Ability", 195.))
                            .child(field(&self.hub.added_field, "Added", 150.))
                    })
                    .children((!is_filtered).then(|| {
                        Button::new("more-filters")
                            .label(if has_more {
                                "Fewer filters"
                            } else {
                                "More filters"
                            })
                            .outline()
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_part("filters", cx)))
                    }))
            }));
        let results = match &self.hub.repos {
            _ if engine == Engine::Strata => {
                let text = self.hub.text.read(cx).value();
                self.strata_list(&text, cx)
            }
            Answer::Waiting => ui::note("Asking Hugging Face…").into_any_element(),
            Answer::Failed(why) => h_flex()
                .gap(px(8.))
                .child(ui::note(why.clone()).flex_1())
                .child(
                    Button::new("search-again")
                        .label("Try again")
                        .outline()
                        .on_click(cx.listener(|this, _, _, cx| this.search_hub(cx))),
                )
                .into_any_element(),
            Answer::Here(repos) => self.found(repos, cx),
        };
        v_flex()
            .gap(px(24.))
            .child(header)
            .children(self.jobs_section(cx))
            .child(bar)
            .child(results)
            .into_any_element()
    }

    /// The repositories that the filters let through.
    fn found(&self, repos: &[Repo], cx: &mut Context<Self>) -> AnyElement {
        let hardware = self.hub.filter.hardware;
        let kept: Vec<_> = self
            .matching(repos, cx)
            .filter(|repo| hardware == Hardware::Any || hardware.keeps(self.repo_fit(repo, cx)))
            .collect();
        // Filtering by it takes the sizes of all, and otherwise of those in view.
        let rows = match hardware {
            Hardware::Any => self.hub.rows,
            _ => usize::MAX,
        };
        let unknown = self
            .matching(repos, cx)
            .take(rows)
            .filter(|repo| self.hub.sizes.is_missing(self.hub.engine, repo))
            .count();
        let reading = match unknown {
            0 => String::new(),
            n if self.hub.sizes.waiting => {
                format!(" · {n} more to check, which takes minutes as Hugging Face limits it")
            }
            n => format!(" · checking {n} more"),
        };
        if kept.is_empty() && unknown > 0 {
            return ui::note(format!("None yet{reading}")).into_any_element();
        }
        if kept.is_empty() {
            let name = self.hub.engine.name();
            return ui::note(format!(
                "None of the {} models for {name} match",
                repos.len()
            ))
            .into_any_element();
        }
        let rows: Vec<_> = kept
            .iter()
            .take(self.hub.rows)
            .enumerate()
            .map(|(ix, repo)| self.repo_row(ix, repo, cx))
            .collect();
        let free = system::free_disk_bytes(&self.config.models_dir(self.hub.engine))
            .map(|free| format!(" · {} free on the drive", gib(free)))
            .unwrap_or_default();
        let count = format!("{} of {} models{reading}{free}", kept.len(), repos.len());
        let more = kept.len() > rows.len();
        v_flex()
            .gap(px(8.))
            .child(ui::description(count))
            .child(ui::card(rows))
            .children(more.then(|| {
                h_flex().justify_center().child(
                    Button::new("more-models")
                        .label("Show more")
                        .outline()
                        .small()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.hub.rows += ROWS;
                            this.read_sizes(cx);
                            cx.notify();
                        })),
                )
            }))
            .into_any_element()
    }

    /// Those that all filters but the one for hardware let through.
    pub(super) fn matching<'a>(
        &self,
        repos: &'a [Repo],
        cx: &gpui_kit::App,
    ) -> impl Iterator<Item = &'a Repo> + use<'a> {
        let (filter, now) = (self.hub.filter, SystemTime::now());
        let text = self.hub.text.read(cx).value();
        repos
            .iter()
            .filter(move |repo| filter.keeps(repo, &text, now))
    }

    pub(super) fn repo_row(&self, ix: usize, repo: &Repo, cx: &mut Context<Self>) -> AnyElement {
        let files = self
            .hub
            .open
            .as_ref()
            .filter(|(id, _)| *id == repo.id)
            .map(|(_, files)| files);
        let (what, when) = match self.hub.sort {
            Sort::Updated => ("updated", &repo.last_modified),
            _ => ("added", &repo.created_at),
        };
        let date = format!("{what} {}", when.get(..10).unwrap_or("some time ago"));
        let about = format!(
            "{} downloads this month, {} in all · {} likes · {}",
            short(repo.downloads),
            short(repo.downloads_all_time),
            short(repo.likes),
            date
        );
        let label = if files.is_some() { "Hide" } else { "Files" };
        let (id, opened) = (repo.id.clone(), repo.clone());
        let fit = self.repo_fit(repo, cx);
        let buttons = h_flex()
            .gap(px(8.))
            .children(fit.map(|fit| ui::tag(fit.label(), hub_fit::color(fit))))
            .children(
                repo.is_uncensored()
                    .then(|| ui::tag("Abliterated", ui::color::text_secondary())),
            )
            .children(
                repo.is_gated()
                    .then(|| ui::tag("Needs access", ui::color::text_secondary())),
            )
            .child(
                Button::new(("repo-files", ix))
                    .label(label)
                    .accessibility_label(format!("{label} {id}"))
                    .outline()
                    .small()
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.toggle_repo(opened.clone(), cx)),
                    ),
            )
            .child(self.repo_download_button(ix, repo, cx));
        let shown = files.map(|files| match files {
            Answer::Waiting => vec![ui::description("Asking Hugging Face…").into_any_element()],
            Answer::Failed(why) => vec![ui::description(why.clone()).into_any_element()],
            Answer::Here(files) => files
                .iter()
                .enumerate()
                .map(|(ix, file)| self.file_row(ix, file, cx))
                .collect(),
        });
        let page = repo.page();
        let page = Button::new(("repo-page", ix))
            .label("Open its web page")
            .accessibility_label(format!("Open the web page of {}", repo.id))
            .outline()
            .small()
            .on_click(move |_, _, cx| cx.open_url(&page));
        v_flex()
            .when_some(fit.map(hub_fit::color), |el, color| {
                el.bg(color.opacity(0.07))
                    .border_l_2()
                    .border_color(color.opacity(0.7))
            })
            .child(ui::row(repo.id.clone(), Some(about.into()), buttons))
            .children(shown.map(|rows| {
                v_flex()
                    .gap(px(8.))
                    .px(px(16.))
                    .pb(px(12.))
                    .pl(px(32.))
                    .children(rows)
                    .child(h_flex().child(page))
            }))
            .into_any_element()
    }

    /// Loads the model at once if there is only one, and otherwise shows the
    /// files to choose from.
    fn repo_download_button(&self, ix: usize, repo: &Repo, cx: &Context<Self>) -> Button {
        let models: Vec<&Wanted> = self
            .hub
            .sizes
            .files(self.hub.engine, repo)
            .into_iter()
            .flatten()
            .filter(|file| !packs::is_table(&file.path))
            .collect();
        let offers: Vec<_> = models.iter().map(|file| self.offer(file, cx)).collect();
        let loading = offers.iter().find(|offer| offer.is_loading);
        let is_open = self.hub.open.as_ref().is_some_and(|(id, _)| *id == repo.id);
        let button = Button::new(("repo-download", ix)).outline().small();
        let (label, button) = match (&offers[..], loading) {
            (_, Some(offer)) => (offer.label.clone(), button.disabled(true)),
            ([only], _) => {
                let wanted = only.wanted.clone();
                let button = button.disabled(wanted.is_none()).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if let Some(wanted) = wanted.clone() {
                            this.download(wanted, cx);
                        }
                    },
                ));
                (only.label.clone(), button)
            }
            _ => {
                let repo = repo.clone();
                let button = button.disabled(is_open).on_click(
                    cx.listener(move |this, _, _, cx| this.toggle_repo(repo.clone(), cx)),
                );
                ("Download…".into(), button)
            }
        };
        button
            .accessibility_label(format!("{label} {}", repo.id))
            .label(label)
    }

    /// What can be done with `file` now.
    fn offer(&self, file: &Wanted, cx: &gpui_kit::App) -> Offer {
        let engine = self.hub.engine;
        let here = |name: &str| {
            self.packs
                .iter()
                .chain(&self.tables)
                .find(|pack| pack.engine == engine && pack.file.eq_ignore_ascii_case(name))
        };
        // Another model may have its name; then this one also gets its owner's.
        let with_owner = file.with_owner();
        let installed = [file, &with_owner].iter().any(|f| {
            here(&f.file)
                .is_some_and(|pack| pack.bytes == f.size() && !self.model_updates.differs(pack, f))
        });
        let older = [file, &with_owner]
            .into_iter()
            .filter_map(|f| here(&f.file))
            .find(|pack| self.model_updates.differs(pack, file));
        let both_taken = here(&file.file).is_some() && here(&with_owner.file).is_some();
        let job = self.jobs.read(cx).download_of(file);
        let (label, wanted) = match job {
            Some(job) if job.is_active() => {
                let percent = 100 * job.done() / job.bytes.max(1);
                (format!("{percent}%").into(), None)
            }
            Some(job) if job.state == State::Paused => ("Paused".into(), None),
            Some(job) if job.state == State::Waiting => ("Waiting".into(), None),
            Some(_) => ("Failed".into(), None),
            None if installed => ("Installed".into(), None),
            None if older.is_some() => (
                "Update".into(),
                older.map(|pack| file.in_place_of(&pack.file)),
            ),
            None if both_taken => ("Name is taken".into(), None),
            None if here(&file.file).is_some() => ("Download".into(), Some(with_owner)),
            None => ("Download".into(), Some(file.clone())),
        };
        Offer {
            is_loading: job.is_some(),
            label,
            wanted,
        }
    }

    fn file_row(&self, ix: usize, file: &Wanted, cx: &mut Context<Self>) -> AnyElement {
        let engine = self.hub.engine;
        let Offer { label, wanted, .. } = self.offer(file, cx);
        let verdict = self.verdict(file, cx);
        let dir = self.config.models_dir(engine);
        let what = match () {
            _ if packs::is_draft(&file.file) => {
                Some("Draft model: makes the model it is for write faster")
            }
            _ if packs::is_projector(&file.file) => {
                Some("Image reader: comes with a model by itself")
            }
            _ => None,
        };
        let is_too_large = wanted.is_some()
            && system::free_disk_bytes(&dir).is_some_and(|free| free < file.size() + SPARE_BYTES);
        h_flex()
            .gap(px(16.))
            .justify_between()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(ui::description(format!(
                        "{} · {}{}",
                        file.path,
                        gib(file.size()),
                        match file.later.len() {
                            0 => String::new(),
                            later => format!(" in {} files", later + 1),
                        }
                    )))
                    .children(what.map(|what| {
                        ui::text(div(), ui::CAPTION)
                            .text_color(ui::color::text_muted())
                            .child(what)
                    }))
                    .children(verdict.map(|(fit, why)| {
                        ui::text(div(), ui::CAPTION)
                            .text_color(hub_fit::color(fit))
                            .child(format!("{}. {why}", fit.label()))
                    }))
                    .children(is_too_large.then(|| {
                        ui::text(div(), ui::CAPTION)
                            .text_color(ui::color::negative())
                            .child("There is not enough space for it on the drive")
                    })),
            )
            .child(
                Button::new(("download", ix))
                    .accessibility_label(format!("{label} {}", file.path))
                    .label(label)
                    .small()
                    .outline()
                    .disabled(wanted.is_none() || is_too_large)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(wanted) = wanted.clone() {
                            this.download(wanted, cx);
                        }
                    })),
            )
            .into_any_element()
    }
}

/// A button's label, and what it loads if it can.
struct Offer {
    is_loading: bool,
    label: SharedString,
    wanted: Option<Wanted>,
}

fn answer<T>(result: anyhow::Result<T>) -> Answer<T> {
    match result {
        Ok(value) => Answer::Here(value),
        Err(err) => Answer::Failed(format!("{err:#}").into()),
    }
}

/// 1234567 as "1.2M".
fn short(count: u64) -> String {
    match count {
        0..1_000 => count.to_string(),
        1_000..1_000_000 => format!("{:.0}k", count as f64 / 1e3),
        _ => format!("{:.1}M", count as f64 / 1e6),
    }
}
