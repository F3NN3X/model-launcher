//! The first steps for someone new: a folder, an engine, a model, a start.

use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _, div, px,
};

use super::{Launcher, Page, hub_page::Answer};
use crate::{
    config::Config,
    engine::Engine,
    engines,
    fit::{self, Fit},
    packs, ui,
};

/// Models offered to start with.
const OFFERED: usize = 3;

impl Launcher {
    /// Show it by itself to someone who has nothing yet.
    pub(super) fn open_guide_if_new(&mut self, cx: &mut Context<Self>) {
        let has_engine = Engine::ALL
            .into_iter()
            .any(|engine| engines::exe(engine, &self.config.engine_dir(engine)).is_file());
        if !self.config.knows_guide && !has_engine && self.packs.is_empty() {
            self.open_guide(cx);
        }
    }

    pub(super) fn open_guide(&mut self, cx: &mut Context<Self>) {
        self.in_guide = true;
        self.show(Page::Guide, cx);
    }

    /// A server runs, or the user wants no guide.
    pub(super) fn end_guide(&mut self, cx: &mut Context<Self>) {
        if !self.in_guide {
            return;
        }
        self.in_guide = false;
        if self.page == Page::Guide {
            self.page = Page::Preset;
        }
        let config = Config {
            knows_guide: true,
            ..self.config.clone()
        };
        self.set_config(config, cx);
        cx.notify();
    }

    /// The engine to go on with: one that is here, or the one that suits best.
    fn guide_engine(&self, cx: &gpui_kit::App) -> Option<(Engine, &'static str)> {
        let recommended = fit::recommended(self.pc(cx)?, engines::has_cublas());
        let is_here = |engine: &Engine| self.has_engine(*engine);
        let here = recommended
            .map(|(engine, _)| engine)
            .into_iter()
            .chain(Engine::ALL)
            .find(is_here);
        here.map(|engine| (engine, "Installed")).or(recommended)
    }

    fn has_engine(&self, engine: Engine) -> bool {
        engines::exe(engine, &self.config.engine_dir(engine)).is_file()
    }

    pub(super) fn prepare_guide(&mut self, cx: &mut Context<Self>) {
        self.check_engines(cx);
        if let Some((engine, _)) = self.guide_engine(cx) {
            self.hub.engine = engine;
            self.search_hub(cx);
            self.read_sizes(cx);
        }
    }

    pub(super) fn guide_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let header = ui::page_header(
            "Get started",
            "A folder, an engine and a model, and your apps can use it",
            Button::new("skip-guide")
                .label("Skip this")
                .outline()
                .small()
                .on_click(cx.listener(|this, _, _, cx| this.end_guide(cx))),
        );
        let page = v_flex()
            .gap(px(24.))
            .child(header)
            .child(self.folder_section(cx))
            .children(self.jobs_section(cx));
        if self.pc(cx).is_none() {
            return page
                .child(ui::note("Looking at this PC…"))
                .into_any_element();
        }
        let Some((engine, why)) = self.guide_engine(cx) else {
            let why = "None of the engines runs on this PC. They need an NVIDIA card, a GTX 10 or newer, with a current driver.";
            return page.child(ui::note(why)).into_any_element();
        };
        let engine_row = if self.has_engine(engine) {
            ui::row(engine.name(), Some("Installed".into()), done())
        } else {
            ui::row(engine.name(), Some(why.into()), div())
        };
        let install = (!self.has_engine(engine)).then(|| self.latest_row(engine, cx));
        let others = Button::new("other-engines")
            .label("Other engines")
            .outline()
            .small()
            .on_click(cx.listener(|this, _, _, cx| this.show(Page::Engines, cx)));
        page.child(ui::section(
            "Engine",
            Some("The program that runs the models"),
            v_flex()
                .gap(px(8.))
                .child(ui::card(std::iter::once(engine_row).chain(install)))
                .child(h_flex().child(others)),
        ))
        .child(ui::section(
            "Model",
            Some("Popular ones that fit your card"),
            self.guide_models(engine, cx),
        ))
        .children(self.guide_start(engine, cx))
        .into_any_element()
    }

    fn guide_models(&self, engine: Engine, cx: &mut Context<Self>) -> AnyElement {
        let more = Button::new("more-in-hub")
            .label("More models")
            .outline()
            .small()
            .on_click(cx.listener(|this, _, _, cx| this.show(Page::Hub, cx)));
        let rows: Vec<_> = match &self.hub.repos {
            _ if self.hub.engine != engine => Vec::new(),
            Answer::Here(repos) => {
                let fit: Vec<_> = repos
                    .iter()
                    .filter(|repo| !repo.is_gated() && !packs::needs_table(engine, &repo.id))
                    .filter(|repo| self.repo_fit(repo, cx) == Some(Fit::Works))
                    .take(OFFERED)
                    .collect();
                fit.into_iter()
                    .enumerate()
                    .map(|(ix, repo)| self.repo_row(ix, repo, cx))
                    .collect()
            }
            Answer::Failed(why) => return ui::note(why.clone()).into_any_element(),
            Answer::Waiting => Vec::new(),
        };
        let list = if rows.is_empty() {
            ui::note("Asking Hugging Face…").into_any_element()
        } else {
            ui::card(rows).into_any_element()
        };
        v_flex()
            .gap(px(8.))
            .child(list)
            .child(h_flex().child(more))
            .into_any_element()
    }

    /// The last step, once there is a model for an engine that is here.
    fn guide_start(&self, engine: Engine, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pack = self
            .packs
            .iter()
            .find(|pack| pack.engine == engine)?
            .clone();
        // It is offered above after a download.
        if !self.has_engine(engine) || !self.fresh.is_empty() {
            return None;
        }
        let name: SharedString = packs::name(&pack.file).to_string().into();
        let has_preset = self
            .config
            .presets
            .iter()
            .position(|p| p.model == pack.file);
        let button = Button::new("guide-start")
            .label("Start")
            .accessibility_label(format!("Start {name}"))
            .primary()
            .small()
            .on_click(cx.listener(move |this, _, window, cx| {
                match has_preset {
                    Some(ix) => this.select(ix, window, cx),
                    None => this.add_preset_for(&pack, window, cx),
                }
                this.start_or_ask(window, cx);
            }));
        let row = ui::row(name, Some("Is here and ready to start".into()), button);
        Some(ui::section("Start", None, ui::card([row])).into_any_element())
    }
}

fn done() -> impl IntoElement {
    ui::tag("Done", ui::color::positive())
}
