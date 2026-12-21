//! Finding models on Hugging Face and downloading them.

use gpui_kit::component::{
    Disableable as _, Selectable as _, Sizable as _,
    button::Button,
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, ParentElement as _, SharedString,
    Styled as _, Subscription, Task, Window, div, px,
};

use super::{Launcher, Page};
use crate::{
    engine::Engine,
    hub::{self, Repo},
    jobs::{Work, gib},
    transfer::Wanted,
    ui,
};

/// Something asked of Hugging Face.
enum Answer<T> {
    Waiting,
    Here(T),
    Failed(SharedString),
}

pub(super) struct Hub {
    engine: Engine,
    text: Entity<InputState>,
    /// What the results are for, to not ask the same again.
    asked: Option<(Engine, String)>,
    repos: Answer<Vec<Repo>>,
    /// The repository whose files are shown.
    open: Option<(String, Answer<Vec<Wanted>>)>,
    /// Dropping one drops its answer, so an old one never replaces a newer.
    search: Option<Task<()>>,
    listing: Option<Task<()>>,
}

impl Hub {
    pub fn new(window: &mut Window, cx: &mut Context<Launcher>) -> (Self, Subscription) {
        let text = cx.new(|cx| InputState::new(window, cx).placeholder("Search by name"));
        let sub = cx.subscribe(&text, |this: &mut Launcher, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                this.search_hub(cx);
            }
        });
        let hub = Self {
            engine: Engine::Basalt,
            text,
            asked: None,
            repos: Answer::Waiting,
            open: None,
            search: None,
            listing: None,
        };
        (hub, sub)
    }
}

impl Launcher {
    /// Search for `text`, made for `engine`, and show the results.
    pub(super) fn find_in_hub(
        &mut self,
        engine: Engine,
        text: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.hub.engine = engine;
        self.hub
            .text
            .update(cx, |state, cx| state.set_value(text, window, cx));
        self.show(Page::Hub, cx);
    }

    /// Ask for what the page is set to, unless its results are here already.
    pub(super) fn search_hub(&mut self, cx: &mut Context<Self>) {
        let engine = self.hub.engine;
        let text = self.hub.text.read(cx).value().trim().to_string();
        let asked = Some((engine, text.clone()));
        if self.hub.asked == asked && !matches!(self.hub.repos, Answer::Failed(_)) {
            return;
        }
        self.hub.asked = asked;
        self.hub.repos = Answer::Waiting;
        self.hub.open = None;
        self.hub.search = Some(cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move { hub::search(engine, &text) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.hub.repos = answer(found);
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Show or hide the files of `repo`.
    fn toggle_repo(&mut self, repo: String, cx: &mut Context<Self>) {
        if self.hub.open.as_ref().is_some_and(|(id, _)| *id == repo) {
            self.hub.open = None;
            return cx.notify();
        }
        let engine = self.hub.engine;
        self.hub.open = Some((repo.clone(), Answer::Waiting));
        self.hub.listing = Some(cx.spawn(async move |this, cx| {
            let id = repo.clone();
            let files = cx
                .background_spawn(async move { hub::files(engine, &id) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.hub.open = Some((repo, answer(files)));
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn download(&mut self, wanted: Wanted, cx: &mut Context<Self>) {
        let engine = self.hub.engine;
        let dir = self.config.models_dir(engine);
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
                "From Hugging Face, into {}",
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
        let bar = h_flex()
            .gap(px(16.))
            .child(h_flex().flex_none().gap(px(8.)).children(engines))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Input::new(&self.hub.text).aria_label("Search by name")),
            );
        let results = match &self.hub.repos {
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
            Answer::Here(repos) if repos.is_empty() => {
                ui::note(format!("No models for {} found", engine.name())).into_any_element()
            }
            Answer::Here(repos) => {
                let rows: Vec<_> = repos
                    .iter()
                    .enumerate()
                    .map(|(ix, repo)| self.repo_row(ix, repo, cx))
                    .collect();
                ui::section("Most downloaded", None, ui::card(rows)).into_any_element()
            }
        };
        v_flex()
            .gap(px(24.))
            .child(header)
            .children(self.jobs_section(cx))
            .child(bar)
            .child(results)
            .into_any_element()
    }

    fn repo_row(&self, ix: usize, repo: &Repo, cx: &mut Context<Self>) -> AnyElement {
        let files = self
            .hub
            .open
            .as_ref()
            .filter(|(id, _)| *id == repo.id)
            .map(|(_, files)| files);
        let about = format!(
            "{} downloads · {} likes · updated {}",
            short(repo.downloads),
            short(repo.likes),
            repo.last_modified.get(..10).unwrap_or("some time ago")
        );
        let label = if files.is_some() { "Hide" } else { "Files" };
        let (id, page) = (repo.id.clone(), repo.page());
        let buttons = h_flex()
            .gap(px(8.))
            .child(
                Button::new(("repo-page", ix))
                    .label("Web page")
                    .accessibility_label(format!("Open the web page of {id}"))
                    .outline()
                    .small()
                    .on_click(move |_, _, cx| cx.open_url(&page)),
            )
            .child(
                Button::new(("repo-files", ix))
                    .label(label)
                    .accessibility_label(format!("{label} {id}"))
                    .outline()
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_repo(id.clone(), cx))),
            );
        let shown = files.map(|files| match files {
            Answer::Waiting => vec![ui::description("Asking Hugging Face…").into_any_element()],
            Answer::Failed(why) => vec![ui::description(why.clone()).into_any_element()],
            Answer::Here(files) => files
                .iter()
                .enumerate()
                .map(|(ix, file)| self.file_row(ix, file, cx))
                .collect(),
        });
        v_flex()
            .child(ui::row(repo.id.clone(), Some(about.into()), buttons))
            .children(shown.map(|rows| {
                v_flex()
                    .gap(px(8.))
                    .px(px(16.))
                    .pb(px(12.))
                    .pl(px(32.))
                    .children(rows)
            }))
            .into_any_element()
    }

    fn file_row(&self, ix: usize, file: &Wanted, cx: &mut Context<Self>) -> AnyElement {
        let engine = self.hub.engine;
        let here = |name: &str| {
            self.packs
                .iter()
                .chain(&self.tables)
                .find(|pack| pack.engine == engine && pack.file.eq_ignore_ascii_case(name))
        };
        // Another model may have its name; then this one also gets its owner's.
        let with_owner = file.with_owner();
        let installed = [file, &with_owner]
            .iter()
            .any(|f| here(&f.file).is_some_and(|pack| pack.bytes == f.bytes));
        let (label, wanted) = if self.jobs.read(cx).download_of(file).is_some() {
            ("In progress", None)
        } else if installed {
            ("Installed", None)
        } else if here(&file.file).is_some() {
            ("Download", Some(with_owner))
        } else {
            ("Download", Some(file.clone()))
        };
        h_flex()
            .gap(px(16.))
            .justify_between()
            .child(
                ui::description(format!("{} · {}", file.path, gib(file.bytes)))
                    .flex_1()
                    .min_w_0(),
            )
            .child(
                Button::new(("download", ix))
                    .label(label)
                    .accessibility_label(format!("{label} {}", file.path))
                    .small()
                    .outline()
                    .disabled(wanted.is_none())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(wanted) = wanted.clone() {
                            this.download(wanted, cx);
                        }
                    })),
            )
            .into_any_element()
    }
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
