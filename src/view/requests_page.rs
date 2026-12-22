//! What the last requests were like, for when an app is slow or fails.

use gpui_kit::component::{Disableable as _, Sizable as _, button::Button, switch::Switch, v_flex};
use gpui_kit::{AnyElement, Context, IntoElement, ParentElement as _, Styled as _, px};

use super::Launcher;
use crate::{ui, watch::Seen};

impl Launcher {
    pub(super) fn requests_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let watch = &self.on_demand.watch;
        let seen = watch.all();
        let clear = Button::new("clear-requests")
            .label("Clear")
            .accessibility_label("Clear the requests")
            .outline()
            .small()
            .disabled(seen.is_empty())
            .on_click(cx.listener(|this, _, _, cx| {
                this.on_demand.watch.clear();
                cx.notify();
            }));
        let switch = ui::row(
            "Watch requests",
            Some("Until you close the app. Nothing is saved, and what was asked or answered is not looked at, except for an error".into()),
            Switch::new("watch-requests")
                .accessibility_label("Watch requests")
                .checked(watch.is_on())
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    this.on_demand.watch.set(*on);
                    cx.notify();
                })),
        );
        let page = v_flex()
            .gap(px(24.))
            .child(ui::page_header(
                "Activity",
                "Why an app is slow or fails: the last 50 requests",
                clear,
            ))
            .child(self.activity_tabs(cx))
            .child(ui::card([switch]));
        if seen.is_empty() {
            let note = match watch.is_on() {
                true => "None yet. Use the model in an app.",
                false => "Switch it on, then use the model in an app.",
            };
            return page.child(ui::note(note)).into_any_element();
        }
        page.child(ui::card(seen.iter().map(request_row)))
            .into_any_element()
    }
}

fn request_row(seen: &Seen) -> AnyElement {
    let title = match &seen.asked {
        Some(asked) if *asked != seen.model => format!("{asked}, answered by {}", seen.model),
        _ => seen.model.clone(),
    };
    let mut about = vec![
        seen.at.clone(),
        seen.path.clone(),
        format!("{} sent", size(seen.sent)),
    ];
    if let Some(read) = seen.tokens.0 {
        about.push(format!("{read} tokens read"));
    }
    if let Some(written) = seen.tokens.1 {
        about.push(format!("{written} written"));
    }
    if let Some(first) = seen.first {
        about.push(format!("answer after {:.1} s", first.as_secs_f32()));
    }
    let taken = seen.taken().as_secs_f32();
    about.push(match seen.total {
        Some(_) => format!("{taken:.1} s in all"),
        None => format!("{taken:.0} s until now"),
    });
    let mut about = about.join(" · ");
    if seen.is_cut {
        about.push_str(". It reached the app's limit for an answer, or the end of the context");
    }
    if let Some(error) = &seen.error {
        about = format!("{about}. {error}");
    }
    let (label, color) = match seen {
        _ if seen.is_bad() => ("Failed", ui::color::negative()),
        _ if seen.total.is_none() => ("Under way", ui::color::accent()),
        _ if seen.is_cut => ("Cut off", ui::color::accent()),
        _ => ("Done", ui::color::positive()),
    };
    ui::row(title, Some(about.into()), ui::tag(label, color))
}

fn size(bytes: usize) -> String {
    match bytes {
        0..1_000 => format!("{bytes} bytes"),
        1_000..1_000_000 => format!("{:.0} kB", bytes as f64 / 1e3),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}
