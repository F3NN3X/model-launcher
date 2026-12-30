//! The part of "Get models" for Strata, which has a list of its own.

use std::path::PathBuf;

use gpui_kit::component::{Disableable as _, Sizable as _, button::Button, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, IntoElement, ParentElement as _, SharedString,
    Styled as _, Task, div, prelude::FluentBuilder as _,
};

use super::{Launcher, Page, hub_fit, hub_page::Answer};
use crate::{
    engine::Engine,
    fit::Fit,
    jobs::{SPARE_BYTES, State, Work, gib},
    strata::{self, Model},
    system, ui,
};

/// The list that the Strata in use has.
#[derive(Default)]
pub(super) struct Offers {
    /// The folders of the engine and of the models that it is for.
    asked: Option<(PathBuf, PathBuf)>,
    models: Option<Answer<Vec<Model>>>,
    /// The family whose versions are shown.
    open: Option<String>,
    asking: Option<Task<()>>,
}

impl Launcher {
    /// Ask Strata for its models, unless they are here already.
    pub(super) fn list_strata(&mut self, cx: &mut Context<Self>) {
        let dir = self.config.engine_dir(Engine::Strata);
        if !strata::python(&dir).is_file() {
            self.strata = Offers::default();
            return cx.notify();
        }
        let asked = (dir, self.config.models_dir(Engine::Strata));
        let failed = matches!(self.strata.models, Some(Answer::Failed(_)));
        if self.strata.asked.as_ref() == Some(&asked) && !failed {
            return;
        }
        self.strata.asked = Some(asked.clone());
        self.strata.models = Some(Answer::Waiting);
        self.strata.asking = Some(cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move { strata::list(&asked.0, &asked.1) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.strata.models = Some(match found {
                    Ok(models) => Answer::Here(models),
                    Err(err) => Answer::Failed(format!("{err:#}").into()),
                });
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn strata_list(&self, text: &str, cx: &mut Context<Self>) -> AnyElement {
        let models = match &self.strata.models {
            None => {
                return h_flex()
                    .gap_2()
                    .child(
                        ui::note("Strata brings its own list of models. Install it first").flex_1(),
                    )
                    .child(
                        Button::new("strata-engines")
                            .label("Go to Engines")
                            .outline()
                            .on_click(cx.listener(|this, _, _, cx| this.show(Page::Engines, cx))),
                    )
                    .into_any_element();
            }
            Some(Answer::Waiting) => return ui::note("Asking Strata…").into_any_element(),
            Some(Answer::Failed(why)) => {
                return h_flex()
                    .gap_2()
                    .child(ui::note(why.clone()).flex_1())
                    .child(
                        Button::new("ask-strata-again")
                            .label("Try again")
                            .outline()
                            .on_click(cx.listener(|this, _, _, cx| this.list_strata(cx))),
                    )
                    .into_any_element();
            }
            Some(Answer::Here(models)) => models,
        };
        let families = families(models, text);
        if families.is_empty() {
            return ui::note("None of Strata's models match").into_any_element();
        }
        let free = system::free_disk_bytes(&self.config.models_dir(Engine::Strata));
        let free_text = free.map_or(String::new(), |free| {
            format!(" · {} free on the drive", gib(free))
        });
        let shown: usize = families.iter().map(|(_, versions)| versions.len()).sum();
        let count = format!("{shown} of {} versions{free_text}", models.len());
        // Whoever searches wants to see what was found.
        let all_open = !text.trim().is_empty();
        let rows = families
            .into_iter()
            .enumerate()
            .map(|(ix, (family, versions))| {
                let is_open = all_open || self.strata.open.as_deref() == Some(family);
                self.family_row(ix, family, &versions, (is_open, all_open), free, cx)
            });
        let rows: Vec<_> = rows.collect();
        v_flex()
            .gap_2()
            .child(ui::description(count))
            .child(ui::card(rows))
            .into_any_element()
    }

    fn family_row(
        &self,
        ix: usize,
        family: &str,
        versions: &[&Model],
        (is_open, is_fixed): (bool, bool),
        free: Option<u64>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sizes = versions.iter().map(|model| model.bytes());
        let least = gib(sizes.clone().min().unwrap_or(0));
        let most = gib(sizes.max().unwrap_or(0));
        let about = match versions.len() {
            1 => format!("1 version · {least}"),
            n => format!("{n} versions · {least} to {most}"),
        };
        let best = versions
            .iter()
            .map(|model| model.fit().0)
            .max_by_key(|fit| rank(*fit));
        let label = if is_open { "Hide" } else { "Versions" };
        let name = family.to_string();
        let toggle = Button::new(("strata-family", ix))
            .label(label)
            .accessibility_label(format!("{label} {family}"))
            .outline()
            .small()
            .disabled(is_fixed)
            .on_click(cx.listener(move |this, _, _, cx| {
                let open = this.strata.open.take();
                this.strata.open = (open.as_ref() != Some(&name)).then(|| name.clone());
                cx.notify();
            }));
        let buttons = h_flex()
            .gap_2()
            .children(best.map(|fit| ui::tag(fit.label(), hub_fit::color(fit))))
            .child(toggle);
        let rows: Vec<_> = match is_open {
            true => versions
                .iter()
                .map(|model| self.version_row(model, free, cx))
                .collect(),
            false => Vec::new(),
        };
        v_flex()
            .child(ui::row(family.to_string(), Some(about.into()), buttons))
            .when(is_open, |el| {
                el.child(v_flex().gap_3().pl_8().pr_4().pb_3().children(rows))
            })
            .into_any_element()
    }

    fn version_row(&self, model: &Model, free: Option<u64>, cx: &mut Context<Self>) -> AnyElement {
        let is_here = self
            .packs
            .iter()
            .any(|pack| pack.engine == Engine::Strata && pack.file == model.file);
        let job = self.jobs.read(cx).fetch_of(&model.file);
        let label: SharedString = match job {
            Some(job) if job.is_active() => {
                format!("{}%", 100 * job.done() / job.bytes.max(1)).into()
            }
            Some(job) if job.state == State::Paused => "Paused".into(),
            Some(job) if job.state == State::Waiting => "Waiting".into(),
            Some(_) => "Failed".into(),
            None if is_here => "Installed".into(),
            None => "Download".into(),
        };
        let can_load = job.is_none() && !is_here;
        let is_too_large = can_load && free.is_some_and(|free| free < model.bytes() + SPARE_BYTES);
        let (fit, why) = model.fit();
        let caption =
            |text: String, color| ui::text(div(), ui::CAPTION).text_color(color).child(text);
        let wanted = model.clone();
        h_flex()
            .gap_4()
            .justify_between()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(ui::description(format!(
                        "{} · {}",
                        model.name,
                        gib(model.bytes())
                    )))
                    .child(caption(model.about.clone(), ui::color::text_muted()))
                    .child(caption(
                        format!("{}. {why}", fit.label()),
                        hub_fit::color(fit),
                    ))
                    .children(is_too_large.then(|| {
                        caption(
                            "There is not enough space for it on the drive".into(),
                            ui::color::negative(),
                        )
                    })),
            )
            .child(
                Button::new(SharedString::from(format!("fetch-{}", model.file)))
                    .accessibility_label(format!("{label} {} {}", model.family, model.name))
                    .label(label)
                    .small()
                    .outline()
                    .disabled(!can_load || is_too_large)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let work = Work::Fetch {
                            model: Box::new(wanted.clone()),
                            strata: this.config.engine_dir(Engine::Strata),
                        };
                        let dir = this.config.models_dir(Engine::Strata);
                        this.jobs
                            .update(cx, |jobs, cx| jobs.start(Engine::Strata, dir, work, cx));
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}

/// The higher, the better it runs.
fn rank(fit: Fit) -> u8 {
    match fit {
        Fit::No => 0,
        Fit::Maybe => 1,
        Fit::Works => 2,
    }
}

/// The versions with every word of `text`, by family and in Strata's order.
fn families<'a>(models: &'a [Model], text: &str) -> Vec<(&'a str, Vec<&'a Model>)> {
    let text = text.to_lowercase();
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut found: Vec<(&str, Vec<&Model>)> = Vec::new();
    for model in models {
        let name = format!("{} {} {}", model.family, model.name, model.file).to_lowercase();
        if !words.iter().all(|word| name.contains(word)) {
            continue;
        }
        match found.iter_mut().find(|(family, _)| *family == model.family) {
            Some((_, versions)) => versions.push(model),
            None => found.push((&model.family, vec![model])),
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_are_found_by_words_and_kept_by_family() {
        let model = |family: &str, name: &str| -> Model {
            serde_json::from_value(serde_json::json!({
                "file": format!("strata-{name}.json"), "family": family, "name": name,
                "about": "", "download_gb": 1.0, "vram_gb": 1.0, "ram_gb": 0.0,
                "verdict": "fits", "files": [],
            }))
            .unwrap()
        };
        let models = [model("Qwen4", "A"), model("Muse", "A"), model("Qwen4", "B")];
        let names = |text: &str| -> Vec<(String, usize)> {
            let found = families(&models, text);
            found
                .iter()
                .map(|(f, v)| (f.to_string(), v.len()))
                .collect()
        };
        assert_eq!(names(""), [("Qwen4".into(), 2), ("Muse".into(), 1)]);
        assert_eq!(names("qwen4 b"), [("Qwen4".into(), 1)]);
        assert!(names("gemma").is_empty());
    }
}
