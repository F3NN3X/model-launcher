//! The look shared with Rust Panel and Seam: a dark palette, a type scale and
//! the card / row / section building blocks on top of gpui-component.

use gpui_kit::assets::IconName;
use gpui_kit::base::Button;
use gpui_kit::component::{Icon, StyledExt as _, Theme, ThemeMode, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Div, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, div, prelude::FluentBuilder as _, px, rgb, rgba,
    transparent_black,
};

use crate::engine::Engine;

pub const SIDEBAR_WIDTH: f32 = 240.;
pub const TITLE_BAR_HEIGHT: f32 = 48.;
pub const DISPLAY_FONT: &str = "Segoe UI Variable Display";

pub mod color {
    use super::*;

    pub fn sidebar() -> Hsla {
        rgb(0x1A1A1A).into()
    }
    pub fn page() -> Hsla {
        rgb(0x202020).into()
    }
    pub fn card() -> Hsla {
        rgb(0x2A2A2A).into()
    }
    pub fn raised() -> Hsla {
        rgb(0x333333).into()
    }
    pub fn well() -> Hsla {
        rgb(0x1C1C1C).into()
    }
    pub fn hairline() -> Hsla {
        rgba(0xF3F3F314).into()
    }
    pub fn hairline_strong() -> Hsla {
        rgba(0xF3F3F329).into()
    }
    pub fn control_stroke() -> Hsla {
        rgb(0x8A8A8A).into()
    }
    pub fn text() -> Hsla {
        rgb(0xF3F3F3).into()
    }
    pub fn text_secondary() -> Hsla {
        rgb(0xB0B0B0).into()
    }
    pub fn text_muted() -> Hsla {
        rgb(0xA0A0A0).into()
    }
    pub fn accent() -> Hsla {
        rgb(0xFFB020).into()
    }
    pub fn on_accent() -> Hsla {
        rgb(0x1A1A1A).into()
    }
    pub fn positive() -> Hsla {
        rgb(0x4CC38A).into()
    }
    pub fn negative() -> Hsla {
        rgb(0xF07A7D).into()
    }
    pub fn basalt() -> Hsla {
        rgb(0x7FB4F5).into()
    }
    pub fn ninfer() -> Hsla {
        rgb(0xC79BF2).into()
    }
    pub fn ninfer_all() -> Hsla {
        rgb(0xF095C4).into()
    }
}

/// Dark mode with these colours mapped onto gpui-component's tokens, so
/// inputs, selects, switches and buttons match the hand-built pieces.
pub fn apply_theme(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |t| {
        t.font_family = "Segoe UI Variable Text".into();
        t.font_size = px(14.);
        t.radius = px(8.);
        t.radius_lg = px(12.);
        t.shadow = false;

        t.background = color::page();
        t.foreground = color::text();
        t.muted = color::raised();
        t.muted_foreground = color::text_secondary();
        t.border = color::hairline_strong();
        t.input = color::hairline_strong();
        t.ring = color::text();
        t.caret = color::text();
        t.selection = color::accent().opacity(0.35);

        t.primary = color::accent();
        t.primary_hover = color::accent().opacity(0.9);
        t.primary_active = color::accent().opacity(0.8);
        t.primary_foreground = color::on_accent();
        t.button_primary = color::accent();
        t.button_primary_hover = color::accent().opacity(0.9);
        t.button_primary_active = color::accent().opacity(0.8);
        t.button_primary_foreground = color::on_accent();

        t.secondary = color::card();
        t.secondary_hover = color::raised();
        t.secondary_active = color::hairline_strong();
        t.secondary_foreground = color::text();
        t.button_secondary = color::card();
        t.button_secondary_hover = color::raised();
        t.button_secondary_active = color::hairline_strong();
        t.button_secondary_foreground = color::text();

        t.danger = color::negative();
        t.success = color::positive();
        t.accent = color::raised();
        t.accent_foreground = color::text();
        t.popover = color::card();
        t.popover_foreground = color::text();
        t.list_hover = color::raised();
        t.list_active = color::raised();
        t.list_active_border = color::hairline_strong();
        t.switch = color::raised();
        t.switch_thumb = color::text();
        t.group_box = color::card();
        t.title_bar = color::sidebar();
        t.title_bar_border = color::hairline();
        t.window_border = color::hairline();
        t.scrollbar = color::page().opacity(0.);
        t.scrollbar_thumb = color::hairline_strong();
        t.scrollbar_thumb_hover = color::control_stroke();
    });
}

/// Text at one of the type-scale steps: (size, line height).
pub fn text(el: Div, (size, line): (f32, f32)) -> Div {
    el.text_size(px(size)).line_height(px(line))
}

pub const PAGE_TITLE: (f32, f32) = (24., 32.);
pub const BODY: (f32, f32) = (14., 20.);
pub const LABEL: (f32, f32) = (13., 18.);
pub const CAPTION: (f32, f32) = (12., 16.);

/// A 13 px secondary line under a title.
pub fn description(s: impl Into<SharedString>) -> Div {
    text(div(), LABEL)
        .text_color(color::text_secondary())
        .child(s.into())
}

/// Page title with a subtitle on the left and actions on the right.
pub fn page_header(
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    actions: impl IntoElement,
) -> Div {
    h_flex()
        .items_start()
        .justify_between()
        .gap(px(16.))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(4.))
                .child(
                    text(div(), PAGE_TITLE)
                        .font_family(DISPLAY_FONT)
                        .truncate()
                        .child(title.into()),
                )
                .child(description(subtitle).truncate()),
        )
        .child(h_flex().flex_none().gap(px(8.)).child(actions))
}

/// A titled group of cards (no chrome of its own).
pub fn section(title: &'static str, hint: Option<&'static str>, body: impl IntoElement) -> Div {
    v_flex()
        .gap(px(8.))
        .child(
            h_flex()
                .gap(px(8.))
                .items_baseline()
                .child(
                    text(div(), LABEL)
                        .font_semibold()
                        .text_color(color::text_secondary())
                        .child(title),
                )
                .when_some(hint, |el, hint| {
                    el.child(
                        text(div(), CAPTION)
                            .text_color(color::text_muted())
                            .child(hint),
                    )
                }),
        )
        .child(body)
}

/// A card whose rows are separated by hairlines.
pub fn card(rows: impl IntoIterator<Item = AnyElement>) -> Div {
    v_flex()
        .bg(color::card())
        .border_1()
        .border_color(color::hairline())
        .rounded(px(12.))
        .children(rows.into_iter().enumerate().map(|(ix, row)| {
            div()
                .when(ix > 0, |el| el.border_t_1().border_color(color::hairline()))
                .child(row)
        }))
}

/// A setting row: title and optional description left, control right.
pub fn row(
    title: impl Into<SharedString>,
    about: Option<SharedString>,
    control: impl IntoElement,
) -> AnyElement {
    h_flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .min_h(px(if about.is_some() { 56. } else { 48. }))
        .px(px(16.))
        .py(px(8.))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(text(div(), BODY).child(title.into()))
                .when_some(about, |el, about| el.child(description(about))),
        )
        .child(
            h_flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .child(control),
        )
        .into_any_element()
}

/// An 8 px status dot: filled for good or neutral, hollow for a problem.
pub fn dot(color: Hsla, filled: bool) -> Div {
    div()
        .flex_none()
        .size(px(8.))
        .rounded_full()
        .border_1()
        .border_color(color)
        .when(filled, |el| el.bg(color))
}

/// A small mark that says what kind of thing a row is.
pub fn tag(label: &'static str, color: Hsla) -> Div {
    text(div(), CAPTION)
        .flex_none()
        .px(px(6.))
        .rounded(px(4.))
        .bg(color.opacity(0.14))
        .text_color(color)
        .child(label)
}

/// The mark of an engine, in a colour of its own.
pub fn engine_tag(engine: Engine) -> Div {
    let color = match engine {
        Engine::Basalt => color::basalt(),
        Engine::Ninfer => color::ninfer(),
        Engine::NinferAll => color::ninfer_all(),
    };
    tag(engine.name(), color)
}

/// A dashed note, for hints and empty states.
pub fn note(s: impl Into<SharedString>) -> Div {
    h_flex()
        .px(px(16.))
        .py(px(12.))
        .border_1()
        .border_dashed()
        .border_color(color::hairline_strong())
        .rounded(px(12.))
        .child(
            text(div(), LABEL)
                .flex_1()
                .min_w_0()
                .text_color(color::text_secondary())
                .child(s.into()),
        )
}

/// Small grey label above a sidebar group.
pub fn group_label(s: &'static str) -> Div {
    text(div(), CAPTION)
        .px(px(8.))
        .mb(px(4.))
        .text_color(color::text_muted())
        .child(s)
}

/// The app mark: an amber tile with a play sign, as in `assets/app.ico`.
pub fn logo(size: f32) -> Div {
    h_flex()
        .flex_none()
        .justify_center()
        .size(px(size))
        .rounded(px(size * 7. / 32.))
        .bg(color::accent())
        .child(
            Icon::new(IconName::Play)
                .size(px(size * 0.65))
                .text_color(color::on_accent()),
        )
}

/// A button with this app's own look: the kit's unstyled one, which brings Tab
/// focus, Enter and Space, and a role and `name` for screen readers. Its border
/// lights up on keyboard focus.
pub fn pressable(id: impl Into<ElementId>, name: impl Into<SharedString>) -> Button {
    Button::new(id)
        .accessibility_label(name)
        .border_1()
        .border_color(transparent_black())
        .cursor_pointer()
        .focus_visible(|el| el.border_color(color::text()))
}

/// A sidebar navigation item.
pub fn nav_row(
    id: impl Into<ElementId>,
    icon: IconName,
    label: &'static str,
    selected: bool,
) -> Button {
    pressable(id, label)
        .justify_start()
        .gap(px(10.))
        .min_h(px(32.))
        .px(px(7.))
        .rounded(px(6.))
        .when(selected, |el| el.bg(color::raised()))
        .when(!selected, |el| {
            el.text_color(color::text_secondary())
                .hover(|el| el.bg(color::card()))
        })
        .child(Icon::new(icon).size(px(16.)).text_color(if selected {
            color::text()
        } else {
            color::text_muted()
        }))
        .child(text(div(), BODY).child(label))
}
