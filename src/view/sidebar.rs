//! The sidebar: the presets and the app's other pages.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, scroll::ScrollableElement as _, v_flex};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, div,
    prelude::FluentBuilder as _, px,
};

use super::{Launcher, Page};
use crate::{engine::Engine, launch::Launch, preset::Choice as _, server::Status, ui};

impl Launcher {
    pub(super) fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows: Vec<_> = self
            .config
            .presets
            .iter()
            .enumerate()
            .map(|(ix, preset)| {
                let selected = self.page == Page::Preset && self.config.selected == ix;
                let server = self.server_of(preset).map(|server| server.read(cx));
                let running = server.and_then(|server| server.launch());
                let live = running.is_some_and(|running| {
                    running.preset == preset.name
                        && running.same_server(&Launch::new(&self.config, preset))
                });
                let status = server.map_or(Status::Stopped, |server| server.status().clone());
                let lost = !preset.model.is_empty() && !self.has_model(preset);
                let detail = if lost {
                    "Model is missing".into()
                } else if preset.engine == Engine::Other {
                    preset.place()
                } else if self.embeds(preset) {
                    "Code search".into()
                } else if preset.engine == Engine::Strata {
                    preset.summary()
                } else {
                    format!(
                        "{} · {}",
                        preset.context.label(),
                        preset.effective_kv().label()
                    )
                };
                let engine = preset.engine;
                let spoken = format!("{}, {}, {detail}", preset.name, engine.name());
                ui::pressable(("preset", ix), spoken)
                    .justify_start()
                    .gap(px(10.))
                    .min_h(px(40.))
                    .px(px(7.))
                    .rounded(px(6.))
                    .when(selected, |el| el.bg(ui::color::raised()))
                    .when(!selected, |el| {
                        el.text_color(ui::color::text_secondary())
                            .hover(|el| el.bg(ui::color::card()))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| this.select(ix, window, cx)))
                    .child(match &status {
                        Status::Ready if live => ui::dot(ui::color::positive(), true),
                        Status::Asleep if live => ui::dot(ui::color::positive(), false),
                        _ if live => ui::dot(ui::color::accent(), true),
                        _ => ui::dot(ui::color::text_muted(), false),
                    })
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                ui::text(div(), ui::BODY)
                                    .truncate()
                                    .child(preset.name.clone()),
                            )
                            .child(
                                ui::text(div(), ui::CAPTION)
                                    .text_color(if lost {
                                        ui::color::negative()
                                    } else {
                                        ui::color::text_muted()
                                    })
                                    .child(detail),
                            ),
                    )
                    .child(ui::engine_tag(engine))
            })
            .collect();

        v_flex()
            .w(px(ui::SIDEBAR_WIDTH))
            .flex_none()
            .h_full()
            .p(px(12.))
            .bg(ui::color::sidebar())
            .border_r_1()
            .border_color(ui::color::hairline())
            .child(ui::group_label("Presets"))
            .child(
                div().flex_1().min_h_0().child(
                    v_flex()
                        .size_full()
                        .gap(px(2.))
                        .overflow_y_scrollbar()
                        .children(rows)
                        .child(
                            ui::pressable("add", "New preset")
                                .justify_start()
                                .mt(px(4.))
                                .min_h(px(36.))
                                .px(px(8.))
                                .gap(px(10.))
                                .rounded(px(6.))
                                .border_dashed()
                                .border_color(ui::color::hairline_strong())
                                .text_color(ui::color::text_secondary())
                                .hover(|el| el.bg(ui::color::card()))
                                .on_click(cx.listener(|this, _, window, cx| this.add(window, cx)))
                                .child(Icon::new(IconName::Plus).size(px(16.)))
                                .child(ui::text(div(), ui::BODY).child("New preset")),
                        ),
                ),
            )
            .child(
                v_flex()
                    .mt(px(12.))
                    .gap(px(2.))
                    .children(self.in_guide.then(|| {
                        let here = self.page == Page::Guide;
                        ui::nav_row("nav-guide", IconName::BookOpen, "Get started", here)
                            .on_click(cx.listener(|this, _, _, cx| this.show(Page::Guide, cx)))
                    }))
                    .child(
                        ui::nav_row(
                            "nav-models",
                            IconName::Folder,
                            "Models",
                            matches!(self.page, Page::Models | Page::Hub),
                        )
                        .when(self.has_model_updates(), |el| {
                            el.child(ui::tag("Update", ui::color::accent()))
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.show(Page::Models, cx))),
                    )
                    .child(
                        ui::nav_row(
                            "nav-engines",
                            IconName::RefreshCw,
                            "Engines",
                            self.page == Page::Engines,
                        )
                        .when(self.has_engine_updates(), |el| {
                            el.child(ui::tag("Update", ui::color::accent()))
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.show(Page::Engines, cx))),
                    )
                    .child(
                        ui::nav_row("nav-apps", IconName::Globe, "Apps", self.page == Page::Apps)
                            .on_click(cx.listener(|this, _, _, cx| this.show(Page::Apps, cx))),
                    )
                    .child(
                        ui::nav_row(
                            "nav-activity",
                            IconName::ChartPie,
                            "Activity",
                            matches!(self.page, Page::Log | Page::Usage | Page::Requests),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.show(Page::Usage, cx))),
                    )
                    .child(
                        ui::nav_row(
                            "nav-settings",
                            IconName::Settings2,
                            "Settings",
                            self.page == Page::Settings,
                        )
                        .when(self.has_app_update(), |el| {
                            el.child(ui::tag("Update", ui::color::accent()))
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.show(Page::Settings, cx))),
                    )
                    .child(
                        ui::nav_row(
                            "nav-help",
                            IconName::CircleQuestionMark,
                            "Help",
                            self.page == Page::Help,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.open_help(cx))),
                    ),
            )
            .child(
                h_flex().mt(px(12.)).px(px(8.)).child(
                    ui::text(div(), ui::CAPTION)
                        .text_color(ui::color::text_muted())
                        .child(concat!("Model Launcher ", env!("CARGO_PKG_VERSION"))),
                ),
            )
    }
}
