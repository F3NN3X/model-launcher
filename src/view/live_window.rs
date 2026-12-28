//! A window of its own that shows the answer while it is written, with the log
//! and the speed below. It is all there is of what was asked and answered, and
//! it is forgotten when the window closes.

use std::{
    collections::VecDeque,
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, StyledExt as _, TitleBar, h_flex, scroll::ScrollableElement as _, v_flex,
};
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, Context, Div, Entity, EntityId,
    FollowMode, InteractiveElement as _, IntoElement, ListAlignment, ListState, ParentElement as _,
    PathBuilder, Render, SharedString, Styled as _, StyledText, Window, WindowBounds,
    WindowOptions, canvas, div, list, point, prelude::FluentBuilder as _, px, relative, size,
};

use super::Launcher;
use crate::{
    live::{Live, Pace, Talk},
    server::{Line, Server, Status},
    ui,
    usage::grouped,
};

const TICK: Duration = Duration::from_millis(100);
/// Between two points of the curve, in ticks, and how many it has.
const POINT: u32 = 3;
const POINTS: usize = 90;
/// The width that a new curve starts with.
const FEWEST: usize = 20;
/// How long an answer stays once it is done, before the log takes its place.
/// Longer while the pointer is on the window, as someone may be reading it.
const STAYS: Duration = Duration::from_secs(30);
const CURSOR: &str = "▌";
const MONO: &str = "Cascadia Mono";
const TEXT: (f32, f32) = (13., 20.);
const LOG: (f32, f32) = (12., 18.);

impl Launcher {
    /// Open the live window, or bring it to the front.
    pub(super) fn show_live(&mut self, cx: &mut Context<Self>) {
        let is_open = self.live_window.is_some_and(|window| {
            let front = window.update(cx, |_, window, _| window.activate_window());
            front.is_ok()
        });
        if is_open {
            return;
        }
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(760.), px(580.)),
                cx,
            ))),
            window_min_size: Some(size(px(680.), px(400.))),
            ..TitleBar::window_options()
        };
        let launcher = cx.entity();
        let live = self.on_demand.live.clone();
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_window_title("Live window - Model Launcher");
            cx.new(|cx| LiveWindow::new(launcher, live, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = opened.await;
            let _ = this.update(cx, |this, _| match opened {
                Ok((window, _)) => this.live_window = Some(window),
                Err(err) => eprintln!("the live window did not open: {err:#}"),
            });
        })
        .detach();
    }

    /// The server that answers `talk`, or else the one for the chosen preset.
    fn server_live(&self, talk: Option<&Talk>) -> &Entity<Server> {
        talk.and_then(|talk| self.server_for_id(&talk.model))
            .unwrap_or(self.shown_server())
    }
}

pub(super) type Handle = Option<AnyWindowHandle>;

pub(super) struct LiveWindow {
    launcher: Entity<Launcher>,
    live: Arc<Live>,
    server: Entity<Server>,
    talk: Option<Talk>,
    /// Requests under way besides the one shown.
    others: usize,
    pace: Pace,
    speed: f64,
    /// The speed over time.
    curve: VecDeque<f32>,
    ticks: u32,
    /// When the answer shown was done, or last pointed at after that.
    done: Option<Instant>,
    lines: Vec<SharedString>,
    text_list: ListState,
    log_list: ListState,
    /// The server and lines that `log_list` knows of.
    log_seen: (EntityId, Range<usize>),
    is_log_open: bool,
}

/// A list that follows its end until it is scrolled up.
fn following() -> ListState {
    let list = ListState::new(0, ListAlignment::Top, px(200.));
    list.set_follow_mode(FollowMode::Tail);
    list
}

impl LiveWindow {
    fn new(
        launcher: Entity<Launcher>,
        live: Arc<Live>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        live.set(true);
        let server = launcher.read(cx).shown_server().clone();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this
                    .update_in(cx, |this, window, cx| this.look(window, cx))
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
        let log_seen = (server.entity_id(), 0..0);
        Self {
            launcher,
            live,
            server,
            talk: None,
            others: 0,
            pace: Pace::default(),
            speed: 0.,
            curve: VecDeque::new(),
            ticks: 0,
            done: None,
            lines: Vec::new(),
            text_list: following(),
            log_list: following(),
            log_seen,
            is_log_open: true,
        }
    }

    /// Take over what is new since the last look.
    fn look(&mut self, window: &Window, cx: &mut Context<Self>) {
        for note in self.live.take_notes() {
            let server = self.launcher.read(cx).server_for_id(&note.model).cloned();
            if let Some(server) = server {
                server.update(cx, |server, cx| server.note(note.text, cx));
            }
        }
        let was_over = self.talk.as_ref().is_none_or(Talk::is_over);
        let shown = self.live.shown();
        self.others = shown.as_ref().map_or(0, |(_, others)| *others);
        let talk = shown.map(|(talk, _)| talk);
        let is_new = talk.as_ref().map(Talk::id) != self.talk.as_ref().map(Talk::id);
        if is_new {
            self.pace.clear();
            self.curve.clear();
            self.speed = 0.;
            self.done = None;
        }
        self.talk = talk;
        self.server = self
            .launcher
            .read(cx)
            .server_live(self.talk.as_ref())
            .clone();
        let is_over = self.talk.as_ref().is_none_or(Talk::is_over);
        let was_shown = self.is_answer_shown();
        if let Some(talk) = &self.talk {
            if talk.is_writing() {
                self.speed = self.pace.look(Instant::now(), talk.written());
                self.ticks += 1;
                if self.ticks.is_multiple_of(POINT) {
                    self.curve.push_back(self.speed as f32);
                }
                if self.curve.len() > POINTS {
                    self.curve.pop_front();
                }
            } else if is_over && (self.done.is_none() || window.is_window_hovered() && was_shown) {
                self.done = Some(Instant::now());
            }
        }
        self.sync_text(is_new);
        let has_log = self.sync_log(cx);
        let is_shown = self.is_answer_shown();
        // Its status and the memory have no change of their own to wait for.
        self.ticks += u32::from(is_over);
        let is_time = self.ticks.is_multiple_of(10);
        if !is_over || !was_over || is_new || has_log || is_shown != was_shown || is_time {
            cx.notify();
        }
    }

    /// Whether the middle shows an answer, and not only the log.
    fn is_answer_shown(&self) -> bool {
        self.talk.is_some() && self.done.is_none_or(|at| at.elapsed() < STAYS)
    }

    /// Only the lines that changed are measured again.
    fn sync_text(&mut self, is_new: bool) {
        let text = self.talk.as_ref().map_or("", |talk| {
            // The thinking makes way for the answer.
            match talk.answer.trim().is_empty() {
                true => &talk.thinking,
                false => &talk.answer,
            }
        });
        let lines: Vec<&str> = text.trim().lines().collect();
        let same = self.lines.iter().zip(&lines);
        let same = same.take_while(|(old, new)| old == *new).count();
        let before = self.lines.len();
        if is_new {
            self.text_list.reset(0);
            self.text_list.set_follow_mode(FollowMode::Tail);
            self.text_list.splice(0..0, lines.len());
        } else if same < before || same < lines.len() {
            self.text_list.splice(same..before, lines.len() - same);
        }
        self.lines.truncate(same);
        let new = lines[same..].iter().map(|line| line.to_string().into());
        self.lines.extend(new);
    }

    /// Whether the log has other lines than before.
    fn sync_log(&mut self, cx: &App) -> bool {
        let now = (self.server.entity_id(), self.server.read(cx).log_span());
        if now == self.log_seen {
            return false;
        }
        let ((was_of, was), (of, is)) = (&self.log_seen, &now);
        if was_of != of || is.start >= was.end {
            self.log_list.reset(is.len());
            self.log_list.set_follow_mode(FollowMode::Tail);
        } else {
            self.log_list.splice(0..is.start - was.start, 0);
            let end = was.end - is.start;
            self.log_list.splice(end..end, is.end - was.end);
        }
        self.log_seen = now;
        true
    }

    fn title_bar(&self, cx: &App) -> TitleBar {
        let server = self.server.read(cx);
        let launcher = self.launcher.read(cx);
        let preset = launcher.config.preset();
        let (name, engine) = match server.launch() {
            Some(launch) => (launch.preset.clone(), launch.engine),
            None => (preset.name.clone(), preset.engine),
        };
        let dot = match server.status() {
            Status::Ready => ui::dot(ui::color::positive(), true),
            Status::Asleep => ui::dot(ui::color::positive(), false),
            Status::Starting(_) | Status::Stopping => ui::dot(ui::color::accent(), true),
            Status::Stopped => ui::dot(ui::color::text_muted(), false),
            Status::Failed(_) => ui::dot(ui::color::negative(), true),
        };
        let card = launcher.monitor.read(cx).card().cloned();
        TitleBar::new()
            .h(px(ui::TITLE_BAR_HEIGHT))
            .pl(px(12.))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(12.))
                    .child(
                        h_flex()
                            .flex_1()
                            .gap(px(8.))
                            .child(ui::logo(18.))
                            .child(ui::text(div(), ui::BODY).child("Model Launcher")),
                    )
                    .child(
                        h_flex()
                            .min_w_0()
                            .gap(px(8.))
                            .child(dot)
                            .child(
                                ui::text(div(), ui::BODY)
                                    .min_w_0()
                                    .truncate()
                                    .font_semibold()
                                    .child(name),
                            )
                            .child(ui::engine_tag(engine)),
                    )
                    .child(
                        h_flex()
                            .flex_1()
                            .justify_end()
                            .pr(px(8.))
                            .child(ui::description(card.unwrap_or_default()).truncate()),
                    ),
            )
    }

    fn question(&self, talk: &Talk) -> Div {
        let question = match talk.question.is_empty() {
            true => "A request without a text".to_string(),
            false => talk.question.clone(),
        };
        h_flex()
            .flex_none()
            .items_start()
            .gap(px(16.))
            .px(px(20.))
            .py(px(12.))
            .bg(ui::color::well())
            .border_b_1()
            .border_color(ui::color::hairline())
            .child(
                ui::text(div(), (15., 21.))
                    .flex_1()
                    .min_w_0()
                    .line_clamp(2)
                    .child(question),
            )
            .child(
                ui::text(div(), ui::CAPTION)
                    .flex_none()
                    .pt(px(3.))
                    .text_color(ui::color::text_muted())
                    .child(format!("{}, {}", talk.app, talk.at)),
            )
    }

    fn answer(&self, talk: &Talk, cx: &App) -> Div {
        let (label, color) = match talk {
            _ if talk.error.is_some() => ("Failed", ui::color::negative()),
            _ if talk.is_over() => ("Done", ui::color::positive()),
            _ if !talk.answer.trim().is_empty() => ("Answer", ui::color::accent()),
            _ if !talk.thinking.is_empty() => ("Thinking", ui::color::accent()),
            // It may first have to be loaded.
            _ => match self.server.read(cx).status() {
                Status::Starting(_) => ("Loading the model", ui::color::accent()),
                _ => ("Reading", ui::color::accent()),
            },
        };
        let others = match self.others {
            0 => String::new(),
            1 => "1 more request under way · ".into(),
            n => format!("{n} more requests under way · "),
        };
        let phase = ui::text(h_flex(), ui::LABEL)
            .flex_none()
            .justify_between()
            .px(px(20.))
            .pt(px(12.))
            .child(div().font_semibold().text_color(color).child(label))
            .child(
                div()
                    .text_color(ui::color::text_muted())
                    .child(format!("{others}{}", talk.reading())),
            );
        let middle = v_flex().flex_1().min_h_0().child(phase);
        if let Some(error) = &talk.error {
            let why = ui::text(div(), ui::BODY).px(px(20.)).py(px(8.));
            return middle.child(why.child(error.clone()));
        }
        let (lines, is_writing) = (self.lines.clone(), !talk.is_over());
        let state = self.text_list.clone();
        middle.child(
            div()
                .flex_1()
                .min_h_0()
                .px(px(20.))
                .pt(px(8.))
                .pb(px(12.))
                .child(
                    div()
                        .size_full()
                        .child(
                            list(state.clone(), move |ix, _, _| {
                                let is_last = is_writing && ix + 1 == lines.len();
                                let line = lines.get(ix).cloned().unwrap_or_default();
                                let end = line.len();
                                let line = match is_last {
                                    true => format!("{line}{CURSOR}").into(),
                                    false => line,
                                };
                                let cursor = is_last.then(|| {
                                    let color = ui::color::accent().into();
                                    (end..end + CURSOR.len(), color)
                                });
                                let line = StyledText::new(line).with_highlights(cursor);
                                ui::text(div(), TEXT)
                                    .w_full()
                                    .min_h(px(TEXT.1))
                                    .font_family(MONO)
                                    .text_color(ui::color::text_secondary())
                                    .child(line)
                                    .into_any_element()
                            })
                            .size_full(),
                        )
                        .vertical_scrollbar(&state),
                ),
        )
    }

    /// Below the answer, or in its place while there is none.
    fn log(&self, is_alone: bool, cx: &mut Context<Self>) -> Div {
        let is_open = is_alone || self.is_log_open;
        let title = ui::text(div(), ui::CAPTION)
            .text_color(ui::color::text_secondary())
            .child("Log");
        let head = if is_alone {
            let server = self.server.read(cx);
            let state = match (server.status(), server.launch()) {
                (Status::Ready, Some(launch)) => {
                    format!("Waiting for a request at {}/v1", launch.public_url())
                }
                (Status::Failed(why), _) => why.to_string(),
                _ => server.headline(),
            };
            h_flex()
                .gap(px(16.))
                .justify_between()
                .px(px(20.))
                .pt(px(12.))
                .child(title)
                .child(
                    ui::text(div(), ui::CAPTION)
                        .min_w_0()
                        .truncate()
                        .text_color(ui::color::text_muted())
                        .child(state),
                )
                .into_any_element()
        } else {
            let icon = match is_open {
                true => IconName::ChevronDown,
                false => IconName::ChevronRight,
            };
            let name = if is_open {
                "Hide the log"
            } else {
                "Show the log"
            };
            ui::pressable("toggle-log", name)
                .justify_start()
                .w_full()
                .gap(px(8.))
                .px(px(20.))
                .py(px(6.))
                .child(
                    Icon::new(icon)
                        .size(px(12.))
                        .text_color(ui::color::text_muted()),
                )
                .child(title)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.is_log_open = !this.is_log_open;
                    cx.notify();
                }))
                .into_any_element()
        };
        let state = self.log_list.clone();
        let server = self.server.clone();
        let lines = is_open.then(|| {
            div()
                .map(|el| match is_alone {
                    true => el.flex_1().min_h_0(),
                    false => el.h(px(4.5 * LOG.1)),
                })
                .px(px(20.))
                .pb(px(8.))
                .child(
                    div()
                        .size_full()
                        .child(
                            list(state.clone(), move |ix, _, cx| {
                                let line = server.read(cx).log().get(ix).cloned();
                                line.map_or_else(|| div().into_any_element(), log_line)
                            })
                            .size_full(),
                        )
                        .vertical_scrollbar(&state),
                )
        });
        v_flex()
            .map(|el| match is_alone {
                true => el.flex_1().min_h_0().gap(px(8.)),
                false => el
                    .flex_none()
                    .border_t_1()
                    .border_color(ui::color::hairline()),
            })
            .bg(ui::color::well())
            .child(head)
            .children(lines)
    }

    fn figures(&self, cx: &App) -> Div {
        let talk = self.talk.as_ref();
        let is_over = talk.is_none_or(Talk::is_over);
        let speed = match talk {
            Some(talk) if is_over => talk.speed(),
            Some(_) => Some(self.speed),
            None => None,
        };
        let none = || "–".to_string();
        let speed = speed.map_or_else(none, |speed| format!("{speed:.0}"));
        let written = talk.map_or_else(none, |talk| grouped(talk.written()));
        let taken = talk.map_or_else(none, |talk| format!("{:.1}", talk.taken().as_secs_f64()));
        let memory = self.launcher.read(cx).monitor.read(cx).memory();
        let (used, total) = match memory.vram {
            Some((used, total)) => (format!("{used:.1}"), format!("of {total:.1} GiB")),
            None => (none(), String::new()),
        };
        let color = match is_over {
            true => ui::color::text(),
            false => ui::color::accent(),
        };
        let label = if is_over { "Last answer" } else { "Speed now" };
        let speed = figure(label, speed, "tokens/s").text_color(color);
        h_flex()
            .flex_none()
            .items_stretch()
            .bg(ui::color::sidebar())
            .border_t_1()
            .border_color(ui::color::hairline())
            .child(cell(0.25, true).child(speed))
            .child(cell(0.14, false).child(figure("Written", written, "")))
            .child(cell(0.14, false).child(figure("Time", taken, "s")))
            .child(cell(0.24, false).child(figure("Video memory", used, total)))
            .child(
                cell(0.23, false)
                    .gap(px(4.))
                    .child(caption("Speed over time"))
                    .child(self.graph(is_over)),
            )
    }

    fn graph(&self, is_over: bool) -> impl IntoElement + use<> {
        let points: Vec<f32> = self.curve.iter().copied().collect();
        let color = match is_over {
            true => ui::color::text_muted(),
            false => ui::color::accent(),
        };
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let most = points.iter().copied().fold(1., f32::max);
                let step = bounds.size.width / (points.len().max(FEWEST) - 1) as f32;
                let start = bounds.left();
                let at = |ix: usize| {
                    let height = (bounds.size.height - px(2.)) * (points[ix] / most);
                    point(start + step * ix as f32, bounds.bottom() - height - px(1.))
                };
                if points.len() < 2 {
                    return;
                }
                let mut line = PathBuilder::stroke(px(1.5));
                let mut area = PathBuilder::fill();
                line.move_to(at(0));
                area.move_to(point(start, bounds.bottom()));
                area.line_to(at(0));
                for ix in 1..points.len() {
                    line.line_to(at(ix));
                    area.line_to(at(ix));
                }
                area.line_to(point(at(points.len() - 1).x, bounds.bottom()));
                area.close();
                if let Ok(area) = area.build() {
                    window.paint_path(area, color.opacity(0.14));
                }
                if let Ok(line) = line.build() {
                    window.paint_path(line, color);
                }
            },
        )
        .w_full()
        .h(px(32.))
    }
}

impl Drop for LiveWindow {
    fn drop(&mut self) {
        self.live.set(false);
    }
}

fn log_line(line: Line) -> AnyElement {
    let color = match line.is_note {
        true => ui::color::text(),
        false => ui::color::text_muted(),
    };
    ui::text(h_flex(), LOG)
        .w_full()
        .items_start()
        .gap(px(12.))
        .font_family(MONO)
        .text_color(ui::color::text_muted())
        .child(div().flex_none().child(line.at))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .min_h(px(LOG.1))
                .text_color(color)
                .child(line.text),
        )
        .into_any_element()
}

fn cell(share: f32, is_first: bool) -> Div {
    v_flex()
        .w(relative(share))
        .min_w_0()
        .px(px(if is_first { 20. } else { 14. }))
        .pt(px(12.))
        .pb(px(14.))
        .when(!is_first, |el| {
            el.border_l_1().border_color(ui::color::hairline())
        })
}

fn caption(label: &'static str) -> Div {
    ui::text(div(), ui::CAPTION)
        .text_color(ui::color::text_muted())
        .child(label)
}

fn figure(label: &'static str, value: String, unit: impl Into<SharedString>) -> Div {
    v_flex().child(caption(label)).child(
        h_flex()
            .items_baseline()
            .gap(px(4.))
            .child(
                ui::text(div(), (28., 36.))
                    .font_family(ui::DISPLAY_FONT)
                    .font_semibold()
                    .child(value),
            )
            .child(
                ui::text(div(), ui::CAPTION)
                    .text_color(ui::color::text_secondary())
                    .child(unit.into()),
            ),
    )
}

impl Render for LiveWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let talk = self.talk.as_ref().filter(|_| self.is_answer_shown());
        let answer = talk.map(|talk| [self.question(talk), self.answer(talk, cx)]);
        let is_alone = answer.is_none();
        v_flex()
            .id("live")
            .size_full()
            .bg(ui::color::page())
            .text_color(ui::color::text())
            .child(self.title_bar(cx))
            .children(answer.into_iter().flatten())
            .child(self.log(is_alone, cx))
            .child(self.figures(cx))
    }
}
