//! What a preset takes from the pages of its model's makers.

use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _, button::Button, h_flex,
    notification::Notification,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, ParentElement as _, SharedString, Styled as _, Window, px,
};

use super::Launcher;
use crate::{
    advice::{self, Sampling},
    preset::Preset,
    ui,
};

#[derive(Clone, Copy, PartialEq)]
enum Advice {
    Sampling,
    Template,
}

enum Loaded {
    Sampling(Sampling),
    Template(String),
}

impl Launcher {
    /// The repository that the preset's model was downloaded from.
    fn repo_of(&self, preset: &Preset) -> Option<String> {
        let origin = self.model_updates.origins.of(self.pack_of(preset)?)?;
        Some(origin.wanted.repo.clone())
    }

    fn take_advice(&mut self, what: Advice, window: &mut Window, cx: &mut Context<Self>) {
        let preset = self.config.preset();
        let Some(repo) = self.repo_of(preset) else {
            return;
        };
        let of = (preset.engine, preset.model.clone());
        cx.spawn_in(window, async move |this, cx| {
            let loaded = cx
                .background_spawn(async move {
                    match what {
                        Advice::Sampling => advice::sampling(&repo).map(Loaded::Sampling),
                        Advice::Template => advice::template(&repo).map(Loaded::Template),
                    }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Another preset may be shown by now.
                let now = this.config.preset();
                if (now.engine, now.model.clone()) != of {
                    return;
                }
                let note = match loaded {
                    Ok(Loaded::Sampling(sampling)) => {
                        let note = format!("Now uses {}", sampling.summary());
                        this.edit(cx, |p| Preset {
                            sampling: Some(sampling),
                            ..p
                        });
                        Notification::success(note)
                    }
                    Ok(Loaded::Template(template)) => {
                        this.edit(cx, |p| Preset {
                            template: Some(template),
                            ..p
                        });
                        Notification::success("Now uses the makers' newest chat template")
                    }
                    Err(why) => Notification::warning(format!("{why:#}")),
                };
                window.push_notification(note, cx);
            });
        })
        .detach();
    }

    pub(super) fn advice_rows(&self, cx: &Context<Self>) -> [AnyElement; 2] {
        let preset = self.config.preset();
        let is_known = self.repo_of(preset).is_some();
        let buttons = |what: Advice, is_set: bool| {
            let (id, name) = match what {
                Advice::Sampling => ("sampling", "the sampling settings"),
                Advice::Template => ("template", "the chat template"),
            };
            let get = Button::new(id)
                .label("Get from its page")
                .accessibility_label(format!("Get {name} from the model's page"))
                .outline()
                .small()
                .disabled(!is_known)
                .on_click(
                    cx.listener(move |this, _, window, cx| this.take_advice(what, window, cx)),
                );
            let reset = is_set.then(|| {
                Button::new((id, 1usize))
                    .label("Reset")
                    .accessibility_label(format!("Reset {name}"))
                    .outline()
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.edit(cx, |p| match what {
                            Advice::Sampling => Preset {
                                sampling: None,
                                ..p
                            },
                            Advice::Template => Preset {
                                template: None,
                                ..p
                            },
                        })
                    }))
            });
            h_flex().gap(px(8.)).children(reset).child(get)
        };
        let unknown = "Only for models that are known from Hugging Face";
        let sampling: SharedString = match &preset.sampling {
            Some(sampling) => sampling.summary().into(),
            None if !is_known => unknown.into(),
            None => "How the next word is picked, if an app does not say".into(),
        };
        let template = match &preset.template {
            Some(_) => "The makers' own, from the model's page",
            None if !is_known => unknown,
            None => "The one in the model file, which is usually right",
        };
        [
            ui::row(
                "Sampling",
                Some(sampling),
                buttons(Advice::Sampling, preset.sampling.is_some()),
            ),
            ui::row(
                "Chat template",
                Some(template.into()),
                buttons(Advice::Template, preset.template.is_some()),
            ),
        ]
    }
}
