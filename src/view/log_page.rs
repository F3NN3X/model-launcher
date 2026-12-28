//! What the engines print, newest at the bottom.

use gpui_kit::component::{
    Disableable as _, Sizable as _, button::Button, h_flex, scroll::ScrollableElement as _, v_flex,
};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Div, IntoElement, ParentElement as _, Styled as _, div,
    list, px,
};

use super::{Launcher, Page};
use crate::ui;

impl Launcher {
    /// These are all about what the servers did.
    pub(super) fn activity_tabs(&self, cx: &Context<Self>) -> Div {
        let tabs = [
            (Page::Usage, "tab-usage", "Usage"),
            (Page::Log, "tab-log", "Server log"),
            (Page::Requests, "tab-requests", "Requests"),
        ];
        h_flex().gap(px(4.)).children(tabs.map(|(page, id, label)| {
            ui::tab(id, label, self.page == page)
                .on_click(cx.listener(move |this, _, _, cx| this.show(page, cx)))
        }))
    }

    pub(super) fn log_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let server = self.shown_server().read(cx);
        let empty = server.log().is_empty();
        let header = ui::page_header(
            "Activity",
            format!(
                "The last start of “{}”, up to 5,000 lines",
                self.config.preset().name
            ),
            h_flex()
                .gap(px(8.))
                .child(self.report_button("report-from-log", cx).small())
                .child(
                    Button::new("copy-log")
                        .label("Copy all")
                        .outline()
                        .small()
                        .disabled(empty)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let lines: Vec<&str> = this
                                .shown_server()
                                .read(cx)
                                .log()
                                .iter()
                                .map(|line| line.text.as_ref())
                                .collect();
                            let text = lines.join("\n");
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        })),
                ),
        );
        let body = if empty {
            ui::note("Nothing yet. The log fills when a server starts.").into_any_element()
        } else {
            let state = server.log_list().clone();
            let lines = self.shown_server().clone();
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .p(px(12.))
                .rounded(px(8.))
                .bg(ui::color::well())
                .child(
                    div()
                        .size_full()
                        .child(
                            list(state.clone(), move |ix, _, cx| {
                                let line =
                                    lines.read(cx).log().get(ix).map(|line| line.text.clone());
                                ui::text(div(), ui::CAPTION)
                                    .w_full()
                                    .min_h(px(ui::CAPTION.1))
                                    .font_family("Cascadia Mono")
                                    .text_color(ui::color::text_secondary())
                                    .children(line)
                                    .into_any_element()
                            })
                            .size_full(),
                        )
                        .vertical_scrollbar(&state),
                )
                .into_any_element()
        };
        v_flex()
            .size_full()
            .gap(px(16.))
            .px(px(32.))
            .py(px(24.))
            .child(header)
            .child(self.activity_tabs(cx))
            .child(body)
            .into_any_element()
    }
}
