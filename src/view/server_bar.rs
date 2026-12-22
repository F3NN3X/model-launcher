//! The bar under every page: the server's state, and Start and Stop.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, StyledExt as _,
    button::{Button, ButtonVariants as _},
    clipboard::Clipboard,
    h_flex,
    progress::Progress,
    v_flex,
};
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, Styled as _, div,
    prelude::FluentBuilder as _, px,
};

use super::{Launcher, Page};
use crate::{launch::Launch, server::Status, ui};

impl Launcher {
    pub(super) fn server_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let server = self.server.read(cx);
        let status = server.status().clone();
        let running = server.launch().cloned();
        let selected = Launch::new(&self.config, self.config.preset());
        let title = server.headline();
        let speed = server.speed();

        let (dot, detail) = match &status {
            Status::Stopped => (
                ui::dot(ui::color::text_muted(), false),
                match self.on_demand.waits() {
                    true => format!(
                        "Starts “{}” when an app asks for the model",
                        self.config.on_demand_preset().name
                    ),
                    false => format!("Start runs “{}”", selected.preset),
                },
            ),
            Status::Starting(percent) => (
                ui::dot(ui::color::accent(), true),
                percent.map_or("Loading the model".into(), |p| {
                    format!("Loading the model, {p:.0}%")
                }),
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
            .child(self.meters(speed, cx))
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
        let has_log = matches!(status, Status::Failed(_)) && !self.server.read(cx).log().is_empty();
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
        let url = running.public_url();
        actions
            .when(matches!(status, Status::Ready | Status::Asleep), |el| {
                el.child(
                    Button::new("open-page")
                        .label("Open chat page")
                        .outline()
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                )
            })
            .when(!stopping && !running.same_server(selected), |el| {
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
            })
            .child(
                Button::new("stop")
                    .label("Stop")
                    .icon(Icon::new(IconName::Square).size(px(14.)))
                    .outline()
                    .disabled(stopping)
                    .on_click(cx.listener(|this, _, _, cx| this.stop_by_hand(cx))),
            )
            .into_any_element()
    }
}
