//! How much the models were used, and a report for when something is wrong.

use gpui_kit::component::{
    Disableable as _, Selectable as _, Sizable as _, WindowExt as _, button::Button, h_flex,
    notification::Notification, v_flex,
};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, Div, IntoElement, ParentElement as _, Styled as _, div, px,
};

use super::Launcher;
use crate::{
    engine::Engine,
    engines, files, packs, report, system, ui, updates,
    usage::{self, Period, Sum},
};

/// What can be looked back on, in days.
const PERIODS: [(i64, &str); 4] = [(1, "Today"), (7, "7 days"), (30, "30 days"), (400, "All")];
const DAYS_SHOWN: usize = 31;
const LOG_LINES: usize = 80;

impl Launcher {
    pub(super) fn usage_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let Period { all, presets, days } = self.usage.since(usage::today() - self.usage_days + 1);
        let clear = Button::new("clear-usage")
            .label("Clear…")
            .accessibility_label("Clear the usage history")
            .outline()
            .small()
            .disabled(self.usage.since(0).all.requests == 0)
            .on_click(cx.listener(|this, _, window, cx| {
                let clear = |this: &mut Self, _: &mut _, cx: &mut Context<Self>| {
                    this.usage.clear();
                    this.usage.save();
                    cx.notify();
                };
                this.confirm(
                    "Clear the usage history?".into(),
                    "The numbers of all days are deleted.".into(),
                    Vec::new(),
                    "Clear".into(),
                    clear,
                    window,
                    cx,
                );
            }));
        let header = ui::page_header(
            "Activity",
            "Only numbers are kept, on this computer; not what was asked or answered",
            clear,
        );
        let periods = PERIODS.map(|(days, label)| {
            Button::new(("usage-days", days as usize))
                .label(label)
                .outline()
                .toggled(days == self.usage_days)
                .selected(days == self.usage_days)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.usage_days = days;
                    cx.notify();
                }))
        });
        let page = v_flex()
            .gap(px(24.))
            .child(header)
            .child(self.activity_tabs(cx))
            .child(h_flex().gap(px(8.)).children(periods));
        if all.requests == 0 {
            let note = "Nothing in this time. Requests to a server that this app runs are counted.";
            return page.child(ui::note(note)).into_any_element();
        }
        let list = |rows: Vec<(String, Sum)>| {
            ui::card(rows.into_iter().map(|(title, sum)| sum_row(title, &sum)))
        };
        let days = days.into_iter().take(DAYS_SHOWN);
        let days = days.map(|(day, sum)| (usage::date(day), sum)).collect();
        page.child(totals(&all))
            .child(ui::section("By preset", None, list(presets)))
            .child(ui::section("By day", None, list(days)))
            .into_any_element()
    }

    /// Copies what helps to find a problem.
    pub(super) fn report_button(&self, id: &'static str, cx: &Context<Self>) -> Button {
        Button::new(id)
            .label("Copy report")
            .accessibility_label("Copy a report for a problem")
            .outline()
            .on_click(cx.listener(|this, _, window, cx| {
                let text = this.report(cx);
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                let note = "The report is copied. Look it over before you post it";
                window.push_notification(Notification::success(note), cx);
            }))
    }

    fn report(&self, cx: &gpui_kit::App) -> String {
        let mut lines = vec![format!("Model Launcher {}", updates::VERSION)];
        lines.push(match self.pc(cx).flatten() {
            Some(pc) => format!(
                "Card: compute {}.{}, {} · RAM: {}",
                pc.compute.0,
                pc.compute.1,
                crate::jobs::gib(pc.vram),
                crate::jobs::gib(pc.ram)
            ),
            None => "Card: none from NVIDIA found".into(),
        });
        let memory = self.monitor.read(cx).memory();
        if let Some((used, total)) = memory.vram {
            lines.push(format!("Video memory: {used:.1} of {total:.1} GiB in use"));
        }
        if let Some(free) = system::free_ram_gib() {
            lines.push(format!("Free RAM: {free:.1} GiB"));
        }
        for engine in Engine::ALL {
            let version = match self.config.managed_version(engine) {
                Some(version) => version.to_string(),
                None if engines::exe(engine, &self.config.engine_dir(engine)).is_file() => {
                    "the user's own copy".into()
                }
                None => "not installed".into(),
            };
            lines.push(format!("{}: {version}", engine.name()));
        }
        let preset = self.config.preset();
        lines.push(format!(
            "Preset: {}, {}, {}",
            preset.engine.name(),
            packs::name(&preset.model),
            preset.summary()
        ));
        let server = self.shown_server().read(cx);
        lines.push(format!("Server: {:?}", server.status()));
        lines.push(format!("\nLog, last {LOG_LINES} lines:"));
        let log = server.log();
        let skipped = log.len().saturating_sub(LOG_LINES);
        lines.extend(log.iter().skip(skipped).map(|line| line.to_string()));
        report::redact(&lines.join("\n"), &files::home())
    }
}

fn totals(sum: &Sum) -> Div {
    let figure = |label: &'static str, value: String| {
        v_flex()
            .flex_1()
            .gap(px(2.))
            .px(px(16.))
            .py(px(12.))
            .child(ui::text(div(), ui::PAGE_TITLE).child(value))
            .child(ui::description(label))
    };
    let speed = sum
        .speed()
        .map_or("–".into(), |speed| format!("{speed:.0}"));
    ui::card([h_flex()
        .child(figure("requests", grouped(sum.requests)))
        .child(figure("tokens read", short(sum.prompt)))
        .child(figure("tokens written", short(sum.written)))
        .child(figure("tokens written per second", speed))
        .into_any_element()])
}

fn sum_row(title: String, sum: &Sum) -> AnyElement {
    let requests = match sum.requests {
        1 => "1 request".into(),
        n => format!("{} requests", grouped(n)),
    };
    let cached = 100 * sum.cached / sum.prompt.max(1);
    let about = format!(
        "{requests} · read {}, {cached}% of it from the cache · wrote {}",
        short(sum.prompt),
        short(sum.written)
    );
    let speed = sum
        .speed()
        .map(|speed| ui::description(format!("{speed:.0} tokens/s")));
    ui::row(title, Some(about.into()), h_flex().children(speed))
}

/// 1234567 as "1.2M".
fn short(count: u64) -> String {
    match count {
        0..10_000 => grouped(count),
        10_000..1_000_000 => format!("{:.0}k", count as f64 / 1e3),
        _ => format!("{:.1}M", count as f64 / 1e6),
    }
}

/// 1234 as "1,234".
fn grouped(count: u64) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (ix, digit) in digits.chars().enumerate() {
        if ix > 0 && (digits.len() - ix).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}
