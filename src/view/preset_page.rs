//! The form for the selected preset.

use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariant},
    h_flex,
    input::{Input, NumberInput},
    select::Select,
    v_flex,
};
use gpui_kit::{
    AnyElement, Context, Div, Entity, IntoElement, ParentElement as _, SharedString, Styled as _,
    Window, div, prelude::FluentBuilder as _, px,
};

use super::{Launcher, form::Options};
use crate::{
    engine::Engine,
    jobs::gib,
    packs,
    preset::{Choice, Preset},
    system, ui,
};

const WIDE: f32 = 340.;
const NARROW: f32 = 180.;

impl Launcher {
    pub(super) fn preset_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let (f, p) = (&self.fields, self.config.preset());
        let running = self.servers.any_runs(cx);
        let header = ui::page_header(
            p.name.clone(),
            "Changes are saved as you make them and used at the next start",
            h_flex()
                .gap(px(8.))
                .child(
                    Button::new("recommended")
                        .label("Recommended settings")
                        .tooltip("The best ones for this model and PC")
                        .outline()
                        .small()
                        .disabled(self.recommended(cx).is_none())
                        .on_click(
                            cx.listener(|this, _, window, cx| this.use_recommended(window, cx)),
                        ),
                )
                .child(
                    Button::new("duplicate")
                        .label("Duplicate")
                        .outline()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.duplicate(window, cx))),
                )
                .child(
                    Button::new("delete")
                        .label("Delete")
                        .outline()
                        .small()
                        .disabled(self.config.presets.len() == 1)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.confirm_delete(window, cx)),
                        ),
                ),
        );

        let memory_row = self.shortage(p, cx).map(|(why, fitted)| {
            let button = fitted.map(|fitted| {
                Button::new("fit-preset")
                    .label("Use settings that fit")
                    .outline()
                    .small()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let (context, kv) = (fitted.context, fitted.kv);
                        this.edit(cx, |p| Preset { context, kv, ..p });
                        this.sync(false, window, cx);
                    }))
            });
            ui::row(
                "Will probably not fit",
                Some(format!("{why}. This is an estimate").into()),
                h_flex().children(button),
            )
        });
        let is_remote = p.engine == Engine::Other;
        let embeds = f.traits.embeds() && p.engine == Engine::LlamaCpp;
        let model = [
            ui::row(
                "Preset name",
                None,
                div()
                    .w(px(WIDE))
                    .child(Input::new(&f.name).aria_label("Preset name")),
            ),
            if is_remote {
                fixed_row(
                    "Model",
                    format!("{} on the server at {}", p.model, p.server),
                )
            } else {
                ui::row(
                    "Model",
                    Some(self.model_about()),
                    div().w(px(WIDE)).child(
                        Select::new(&f.model)
                            .accessibility_label("Model")
                            .placeholder("Choose a model"),
                    ),
                )
            },
        ];
        let model = ui::card(model.into_iter().chain(memory_row));

        let traits = &f.traits;
        let forced_kv = p.effective_kv() != p.kv;
        let kv_about = if forced_kv {
            "nvfp4 is used, since nothing larger fits this context".into()
        } else {
            p.kv.about(p.engine).into()
        };
        let is_basalt = p.engine == Engine::Basalt;
        let basalt_only = |row: AnyElement| is_basalt.then_some(row);
        let is_strata = p.engine == Engine::Strata;
        let has_kv_choice = !is_strata && (!is_basalt || traits.kvs().len() > 1);
        let context = choice_row("Context", &f.context, p.context, p.engine);
        let memory = [
            Some(if has_kv_choice {
                ui::row(
                    "KV cache",
                    Some(kv_about),
                    div()
                        .w(px(NARROW))
                        .child(Select::new(&f.kv).accessibility_label("KV cache")),
                )
            } else {
                fixed_row(
                    "KV cache",
                    format!("{} picks it for this model", p.engine.name()),
                )
            }),
            basalt_only(choice_row(
                "N-gram table",
                &f.ngram_table,
                p.ngram_table,
                p.engine,
            ))
            .filter(|_| traits.has_table()),
            basalt_only(ui::row(
                "RAM limit",
                Some(ram_about(p.ram_cap_gib, running)),
                div().w(px(NARROW)).child(
                    NumberInput::new(&f.ram_cap)
                        .accessibility_label("RAM limit, GiB")
                        .suffix("GiB"),
                ),
            ))
            .filter(|_| traits.has_experts()),
            basalt_only(choice_row(
                "Unload when idle",
                &f.idle_unload,
                p.idle_unload_secs,
                p.engine,
            )),
        ];

        let is_llama = p.engine == Engine::LlamaCpp;
        let is_relic = p.engine == Engine::Relic;
        let sees = is_remote
            || is_strata
            || !is_relic && packs::can_see(&p.model) && (p.engine.is_ninfer() || traits.can_see());
        let drafting = if is_llama && traits.drafters().len() == 1 {
            fixed_row("Drafting", "This model has no layers or draft model for it")
        } else if p.effective_drafter() == p.drafter {
            choice_row("Drafting", &f.drafter, p.drafter, p.engine)
        } else {
            fixed_row("Drafting", "This model only has MTP")
        };
        let vision = if sees {
            choice_row("Vision", &f.vision, p.vision, p.engine)
        } else if is_llama {
            fixed_row(
                "Vision",
                "Text only: there is no image reader (mmproj file) for this model",
            )
        } else if is_relic {
            fixed_row("Vision", "strata-relic only reads text")
        } else {
            fixed_row("Vision", "This model only reads text")
        };
        let requests = [
            // NInfer-all decides this by itself.
            (p.engine != Engine::NinferAll).then_some(drafting),
            Some(if is_basalt && traits.has_one_slot() {
                fixed_row("Requests at once", "This model answers one at a time")
            } else if is_relic {
                fixed_row("Requests at once", "strata-relic answers one at a time")
            } else if is_strata {
                fixed_row(
                    "Requests at once",
                    "Strata decides by the model and the card. Another number goes under Extra options, such as --parallel 2",
                )
            } else {
                ui::row(
                    "Requests at once",
                    Some("1 to 64; more wait their turn".into()),
                    div().w(px(NARROW)).child(
                        NumberInput::new(&f.parallel).accessibility_label("Requests at once"),
                    ),
                )
            }),
        ];

        let extra = ui::row(
            "Extra options",
            Some(format!("Added to {}'s command as they are", p.engine.name()).into()),
            div()
                .w(px(WIDE))
                .child(Input::new(&f.extra_options).aria_label("Extra options")),
        );

        let page = v_flex()
            .gap(px(24.))
            .child(header)
            .child(model)
            .map(|page| match embeds {
                true => page.child(ui::card(self.embedding_rows())),
                false => page
                    .child(ui::card([context, vision]))
                    .child(self.tests_section(cx)),
            });
        let is_open = self.open_parts.contains("preset");
        let more = ui::fold(
            "preset",
            "More settings",
            if is_remote {
                "Model id"
            } else if embeds {
                "Requests at once, model id"
            } else {
                "Memory, drafting, requests at once, model id"
            },
            is_open,
        )
        .on_click(cx.listener(|this, _, _, cx| this.toggle_part("preset", cx)));
        let page = page.child(more);
        if !is_open {
            return page.into_any_element();
        }
        let shared = &self.config.model_id;
        let own_id = ui::row(
            "Model id",
            Some(
                match p.own_id.is_empty() {
                    true => format!("Shares {shared}, so it takes the place of a preset that runs. Give it one of its own to run beside the others"),
                    false => "Runs beside the others. Apps pick it by this name".into(),
                }
                .into(),
            ),
            div()
                .w(px(NARROW))
                .child(Input::new(&f.own_id).aria_label("Model id of its own")),
        );
        if is_remote {
            return page.child(ui::card([own_id])).into_any_element();
        }
        if embeds {
            // The first is about drafting.
            let [_, at_once] = requests;
            let rows = at_once.into_iter().chain([own_id, extra]);
            return page.child(ui::card(rows)).into_any_element();
        }
        let advice = is_llama.then(|| self.advice_rows(cx));
        let lora = (f.adapters.len() > 1).then(|| {
            ui::row(
                "LoRA adapter",
                Some("Changes the model as someone trained it to".into()),
                div()
                    .w(px(WIDE))
                    .child(Select::new(&f.lora).accessibility_label("LoRA adapter")),
            )
        });
        let apps = std::iter::once(own_id)
            .chain(lora)
            .chain(advice.into_iter().flatten())
            .chain([extra]);
        page.child(ui::section(
            "Memory",
            None,
            ui::card(memory.into_iter().flatten()),
        ))
        .child(ui::section(
            "Requests",
            None,
            ui::card(requests.into_iter().flatten()),
        ))
        .child(ui::section("Advanced", None, ui::card(apps)))
        .into_any_element()
    }

    pub(super) fn embeds(&self, preset: &Preset) -> bool {
        let traits = self.config.traits(preset);
        traits.is_some_and(|traits| traits.embeds())
    }

    /// For a model that chats with nobody.
    fn embedding_rows(&self) -> [AnyElement; 2] {
        let preset = self.config.preset();
        let id = self.config.id_of(preset);
        [
            fixed_row(
                "Makes code searchable",
                format!(
                    "For apps that find code by its meaning. Continue is set up for it; others ask for {id} at /v1/embeddings"
                ),
            ),
            fixed_row(
                "Longest text",
                format!("{} tokens in one piece", preset.context.0),
            ),
        ]
    }

    pub(super) fn toggle_part(&mut self, part: &'static str, cx: &mut Context<Self>) {
        if !self.open_parts.remove(part) {
            self.open_parts.insert(part);
        }
        cx.notify();
    }

    /// A part of a page that is only shown when it is folded out.
    pub(super) fn fold(
        &self,
        part: &'static str,
        title: &'static str,
        about: &'static str,
        cx: &mut Context<Self>,
        body: impl FnOnce(&Self, &mut Context<Self>) -> Div,
    ) -> Div {
        let is_open = self.open_parts.contains(part);
        let row = ui::fold(part, title, about, is_open)
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_part(part, cx)));
        let body = is_open.then(|| body(self, cx));
        v_flex().gap(px(8.)).child(row).children(body)
    }

    fn model_about(&self) -> SharedString {
        let preset = self.config.preset();
        if preset.model.is_empty() {
            return match self.packs.len() {
                0 => {
                    "None found; get one on the Models page, or set the folders in Settings".into()
                }
                n => format!("{n} found").into(),
            };
        }
        let found = self
            .packs
            .iter()
            .find(|pack| pack.engine == preset.engine && pack.file == preset.model);
        match found {
            Some(pack) => {
                let size = gib(pack.bytes);
                packs::about(&pack.file)
                    .map_or(size.clone(), |about| format!("{about} · {size}"))
                    .into()
            }
            None => {
                let path = self.config.model_path(preset.engine, &preset.model);
                format!("{} was not found", path.display()).into()
            }
        }
    }

    fn confirm_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = SharedString::from(format!("Delete “{}”?", self.config.preset().name));
        let view = cx.entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let view = view.clone();
            alert
                .title(title.clone())
                .description("The preset is removed. The model file stays.")
                .show_cancel(true)
                .ok_text("Delete")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    view.update(cx, |view, cx| view.delete(window, cx));
                    true
                })
        });
    }
}

fn choice_row<T: Choice>(
    title: &'static str,
    state: &Entity<Options>,
    value: T,
    engine: Engine,
) -> AnyElement {
    ui::row(
        title,
        Some(value.about(engine).into()),
        div().w(px(NARROW)).child(
            Select::new(state)
                .accessibility_label(title)
                .placeholder(value.label()),
        ),
    )
}

/// A setting the model leaves no choice in.
fn fixed_row(title: &'static str, why: impl Into<SharedString>) -> AnyElement {
    ui::row(title, Some(why.into()), div())
}

/// Basalt keeps 2 GiB for the system on top of the limit, and other apps need
/// some room too. A running server holds RAM that the next start gets back, so
/// what is free then says nothing.
fn ram_about(cap: u32, running: bool) -> SharedString {
    if cap == 0 {
        return "0: what the model needs, as far as RAM is free".into();
    }
    match system::free_ram_gib().filter(|_| !running) {
        Some(free) if free < f64::from(cap) + 4. => {
            format!("Only {free:.0} GiB is free now, which is tight for this limit").into()
        }
        Some(free) => format!("{free:.0} GiB is free now; 0 lets Basalt decide").into(),
        None => "For what does not fit on the card; 0 lets Basalt decide".into(),
    }
}
