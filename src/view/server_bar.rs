//! The bar under every page: the server's state, and Start and Stop.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    clipboard::Clipboard,
    h_flex,
    progress::Progress,
    v_flex,
};
use gpui_kit::{
    AnyElement, Context, Div, IntoElement, ParentElement as _, Styled as _, div,
    prelude::FluentBuilder as _, px,
};

use super::{Launcher, Page};
use crate::{launch::Launch, server::Status, ui};

impl Launcher {
    pub(super) fn server_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let server = self.shown_server().read(cx);
        let status = server.status().clone();
        let running = server.launch().cloned();
        let selected = Launch::new(&self.config, self.config.preset());
        let title = server.headline();
        let speed = server.speed();

        let (dot, detail) = match &status {
            Status::Stopped => (
                ui::dot(ui::color::text_muted(), false),
                match self.config.on_demand && self.on_demand.waits_for(&selected.model.id) {
                    true => {
                        let id = &selected.model.id;
                        let starts = self.config.preset_for(id).unwrap_or(self.config.preset());
                        format!("Starts “{}” when an app asks for {id}", starts.name)
                    }
                    false => format!("Start runs “{}”", selected.preset),
                },
            ),
            Status::Starting(percent) => (
                ui::dot(ui::color::accent(), true),
                percent.map_or("Loading the model".into(), |p| {
                    format!("Loading the model, {p:.0}%")
                }),
            ),
            Status::Ready if self.on_demand.problem().is_some() => (
                ui::dot(ui::color::negative(), true),
                self.on_demand
                    .problem()
                    .map(|why| why.to_string())
                    .unwrap_or_default(),
            ),
            Status::Ready => (
                ui::dot(ui::color::positive(), true),
                running
                    .as_ref()
                    .map(|r| format!("{}/v1", r.public_url()))
                    .unwrap_or_default(),
            ),
            Status::Asleep => (
                ui::dot(ui::color::positive(), false),
                "The next request loads it again".into(),
            ),
            Status::Stopping => (
                ui::dot(ui::color::accent(), false),
                "Closing the engine".into(),
            ),
            Status::Failed(why) => (ui::dot(ui::color::negative(), true), why.to_string()),
        };
        let failed = matches!(status, Status::Failed(_));
        let state = h_flex().flex_1().min_w_0().gap(px(12.)).child(dot).child(
            v_flex()
                .min_w_0()
                .child(
                    ui::text(div(), ui::BODY)
                        .font_semibold()
                        .truncate()
                        .child(title),
                )
                .child(
                    h_flex()
                        .gap(px(4.))
                        .child(
                            ui::description(detail.clone())
                                .min_w_0()
                                .when(failed, |el| el.text_color(ui::color::negative())),
                        )
                        .when(status == Status::Ready, |el| {
                            el.child(
                                Clipboard::new("copy-endpoint")
                                    .value(detail)
                                    .tooltip("Copy the address")
                                    .accessibility_label("Copy the address"),
                            )
                        }),
                ),
        );

        v_flex()
            .flex_none()
            .w_full()
            .bg(ui::color::sidebar())
            .border_t_1()
            .border_color(ui::color::hairline())
            .when_some(
                match status {
                    Status::Starting(percent) => Some(percent),
                    _ => None,
                },
                |el, percent| {
                    el.child(
                        Progress::new("load")
                            .accessibility_label("Loading the model")
                            .h(px(2.))
                            .color(ui::color::accent())
                            .loading(percent.is_none())
                            .value(percent.unwrap_or(0.)),
                    )
                },
            )
            .child(
                h_flex()
                    .gap(px(16.))
                    .min_h(px(60.))
                    .px(px(32.))
                    .pt(px(12.))
                    .pb(px(6.))
                    .child(state)
                    .child(self.server_actions(&status, running.as_ref(), &selected, cx)),
            )
            .children(self.others_running(cx))
            .child(self.meters(speed, cx))
    }

    /// The servers that run beside the one shown, each with a way to stop it.
    fn others_running(&self, cx: &Context<Self>) -> Option<Div> {
        let shown = self.shown_server().entity_id();
        let mut running = self.servers.running(cx);
        running.retain(|(server, _)| server.entity_id() != shown);
        if running.is_empty() {
            return None;
        }
        let others = running
            .into_iter()
            .enumerate()
            .map(|(ix, (server, launch))| {
                let name = launch.preset.clone();
                let color = match server.read(cx).status() {
                    Status::Ready | Status::Asleep => ui::color::positive(),
                    _ => ui::color::accent(),
                };
                h_flex()
                    .gap(px(6.))
                    .child(ui::dot(color, true))
                    .child(name.clone())
                    .child(
                        Button::new(("stop-other", ix))
                            .icon(Icon::new(IconName::Square).size(px(10.)))
                            .ghost()
                            .xsmall()
                            .tooltip(format!("Stop {name}"))
                            .accessibility_label(format!("Stop {name}"))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.stop_by_hand(&server, cx)),
                            ),
                    )
            });
        let row = ui::text(h_flex(), ui::CAPTION)
            .flex_wrap()
            .gap_x(px(16.))
            .px(px(32.))
            .pb(px(4.))
            .text_color(ui::color::text_secondary())
            .child(
                div()
                    .text_color(ui::color::text_muted())
                    .child("Also running"),
            )
            .children(others);
        Some(row)
    }

    /// Live figures: speed, video memory and RAM.
    fn meters(&self, speed: Option<f32>, cx: &gpui_kit::App) -> impl IntoElement {
        let memory = self.monitor.read(cx).memory();
        let meter = |label: &'static str, value: String| {
            h_flex()
                .gap(px(6.))
                .child(div().text_color(ui::color::text_muted()).child(label))
                .child(value)
        };
        ui::text(h_flex(), ui::CAPTION)
            .flex_wrap()
            .gap_x(px(20.))
            .gap_y(px(2.))
            .px(px(32.))
            .pb(px(12.))
            .text_color(ui::color::text_secondary())
            .children(speed.map(|speed| meter("Speed", format!("{speed:.0} tokens/s"))))
            .children(
                memory.vram.map(|(used, total)| {
                    meter("Video memory", format!("{used:.1} of {total:.1} GiB"))
                }),
            )
            .children(memory.free_ram.map(|free| {
                meter("Free RAM", format!("{free:.1} GiB"))
                    .when(memory.is_low(), |el| el.text_color(ui::color::negative()))
            }))
    }

    fn server_actions(
        &self,
        status: &Status,
        running: Option<&Launch>,
        selected: &Launch,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let actions = h_flex().flex_none().gap(px(8.));
        let has_log =
            matches!(status, Status::Failed(_)) && !self.shown_server().read(cx).log().is_empty();
        let Some(running) = running else {
            return actions
                .when(has_log && self.page != Page::Log, |el| {
                    el.child(
                        Button::new("show-log")
                            .label("Show log")
                            .outline()
                            .on_click(cx.listener(|this, _, _, cx| this.show(Page::Log, cx))),
                    )
                })
                .child(
                    Button::new("start")
                        .label("Start server")
                        .icon(Icon::new(IconName::Play).size(px(16.)))
                        .primary()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_or_ask(window, cx);
                        })),
                )
                .into_any_element();
        };
        let stopping = *status == Status::Stopping;
        // It has other settings only for now.
        let is_tuned = self.is_tuned(&running.model.id);
        // The engine's own, as several can run behind the address for apps.
        let url = running.url();
        actions
            .when(!running.model.embeds, |el| {
                el.child(
                    Button::new("live-window")
                        .label("Live window")
                        .outline()
                        .on_click(cx.listener(|this, _, _, cx| this.show_live(cx))),
                )
            })
            .when(
                matches!(status, Status::Ready | Status::Asleep)
                    && running.remote.is_none()
                    && !running.model.embeds,
                |el| {
                    el.child(
                        Button::new("open-page")
                            .label("Open chat page")
                            .outline()
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                },
            )
            .when(
                !stopping && !is_tuned && !running.same_server(selected),
                |el| {
                    el.child(
                        Button::new("restart")
                            .label(if running.preset == selected.preset {
                                "Restart to apply".to_string()
                            } else {
                                format!("Switch to {}", selected.preset)
                            })
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_or_ask(window, cx);
                            })),
                    )
                },
            )
            .child(
                Button::new("stop")
                    .label("Stop")
                    .icon(Icon::new(IconName::Square).size(px(14.)))
                    .outline()
                    .disabled(stopping)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let server = this.shown_server().clone();
                        this.stop_by_hand(&server, cx)
                    })),
            )
            .into_any_element()
    }
}
