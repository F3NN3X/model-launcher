//! Help: the topics in groups, a search through them, and the one that is open.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Sizable as _,
    button::Button,
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, FontWeight, HighlightStyle,
    InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, StyledText,
    Subscription, Window, div, px,
};

use super::{Launcher, Page, settings_page::Tab};
use crate::{
    help::{self, Block, GROUPS, Place, TOPICS, Topic},
    ui,
};

/// How wide the text of a topic runs.
const TEXT_WIDTH: f32 = 680.;
/// The narrowest a group gets before it has a row of its own.
const GROUP_WIDTH: f32 = 320.;

pub(super) struct Help {
    /// The open topic, by its place in [`TOPICS`].
    topic: Option<usize>,
    query: Entity<InputState>,
}

impl Help {
    pub fn new(window: &mut Window, cx: &mut Context<Launcher>) -> (Self, Subscription) {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search the help"));
        let sub = cx.subscribe(&query, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        (Self { topic: None, query }, sub)
    }

    /// Differs for each view of the page, so that each scrolls by itself.
    pub fn view(&self) -> usize {
        self.topic.map_or(0, |at| at + 1)
    }
}

impl Launcher {
    /// Show all topics, also from inside of one.
    pub(super) fn open_help(&mut self, cx: &mut Context<Self>) {
        self.help.topic = None;
        self.show(Page::Help, cx);
    }

    fn open_topic(&mut self, at: usize, cx: &mut Context<Self>) {
        self.help.topic = Some(at);
        cx.notify();
    }

    fn go_to(&mut self, place: Place, cx: &mut Context<Self>) {
        let page = match place {
            Place::Guide => return self.open_guide(cx),
            Place::Preset => Page::Preset,
            Place::MoreSettings => {
                self.open_parts.insert("preset");
                Page::Preset
            }
            Place::Models => Page::Models,
            Place::GetModels => Page::Hub,
            Place::Engines => Page::Engines,
            Place::Apps => Page::Apps,
            Place::Usage => Page::Usage,
            Place::Log => Page::Log,
            Place::Requests => Page::Requests,
            Place::General | Place::Server | Place::Downloads => {
                self.settings_tab = match place {
                    Place::Server => Tab::Server,
                    Place::Downloads => Tab::Downloads,
                    _ => Tab::General,
                };
                Page::Settings
            }
        };
        self.show(page, cx);
    }

    pub(super) fn help_page(&self, cx: &mut Context<Self>) -> AnyElement {
        match self.help.topic.and_then(|at| TOPICS.get(at)) {
            Some(topic) => self.topic_page(topic, cx),
            None => self.topics_page(cx),
        }
    }

    fn topics_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let query = self.help.query.read(cx).value().trim().to_string();
        let topics = if query.is_empty() {
            // Two columns of about the same length, or one below the other.
            let (left, right) = GROUPS.split_at(3);
            let mut column = |groups: &[(&'static str, &[&str])]| {
                let groups = groups.iter().map(|(name, titles)| group(name, titles, cx));
                v_flex()
                    .flex_1()
                    .min_w(px(GROUP_WIDTH))
                    .gap(px(16.))
                    .children(groups)
            };
            h_flex()
                .flex_wrap()
                .items_start()
                .gap(px(16.))
                .child(column(left))
                .child(column(right))
                .into_any_element()
        } else {
            let found = help::search(&query);
            match found.is_empty() {
                true => ui::note(format!(
                    "Nothing about “{query}”. Try another word, or fewer of them"
                ))
                .into_any_element(),
                false => ui::card(found.into_iter().map(|at| found_row(at, cx))).into_any_element(),
            }
        };
        let report = ui::card([ui::row(
            "Something not working?",
            Some("Copies what helps to find the problem. Look it over before you post it".into()),
            self.report_button("report-from-help", cx),
        )]);
        v_flex()
            .gap(px(24.))
            .child(ui::page_header(
                "Help",
                "What each part of the app does, and where to find it",
                div(),
            ))
            .child(Input::new(&self.help.query).aria_label("Search the help"))
            .child(topics)
            .child(report)
            .into_any_element()
    }

    /// One topic in place of the others: its text, where to find what it is
    /// about, and what to read next.
    fn topic_page(&self, topic: &'static Topic, cx: &mut Context<Self>) -> AnyElement {
        let text = topic.blocks.iter().map(|block| match block {
            Block::Text(text) => paragraph(text),
            Block::List(items) => v_flex().gap(px(6.)).children(items.iter().map(bullet)),
        });
        let places = topic.places.iter().enumerate().map(|(ix, (label, place))| {
            let (label, place) = (*label, *place);
            ui::row(
                label,
                Some(place.name().into()),
                Button::new(("help-place", ix))
                    .label("Go there")
                    .accessibility_label(format!("Go to {label}, {}", place.name()))
                    .outline()
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| this.go_to(place, cx))),
            )
        });
        let places = ui::card(places.collect::<Vec<_>>());
        let related = topic
            .related
            .iter()
            .filter_map(|title| help::position(title));
        let related = ui::card(related.map(|at| topic_row(at, cx)).collect::<Vec<_>>());
        v_flex()
            .gap(px(24.))
            .child(ui::page_header(
                topic.title,
                topic.about,
                Button::new("back-to-help")
                    .label("Back to help")
                    .outline()
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| this.open_help(cx))),
            ))
            .child(v_flex().gap(px(12.)).max_w(px(TEXT_WIDTH)).children(text))
            .children(
                (!topic.places.is_empty()).then(|| ui::section("Where to find it", None, places)),
            )
            .child(ui::section("Related", None, related))
            .into_any_element()
    }
}

/// The topics of one group, under its name.
fn group(name: &'static str, titles: &[&str], cx: &mut Context<Launcher>) -> Div {
    let rows: Vec<_> = titles
        .iter()
        .filter_map(|title| help::position(title))
        .map(|at| topic_row(at, cx))
        .collect();
    ui::section(name, None, ui::card(rows))
}

fn topic_row(at: usize, cx: &mut Context<Launcher>) -> AnyElement {
    row(at, ui::text(div(), ui::BODY).child(TOPICS[at].title), cx)
}

/// A topic with the line under its title, to tell what a search has found.
fn found_row(at: usize, cx: &mut Context<Launcher>) -> AnyElement {
    let topic = &TOPICS[at];
    let text = v_flex()
        .py(px(6.))
        .child(ui::text(div(), ui::BODY).child(topic.title))
        .child(ui::description(topic.about));
    row(at, text, cx)
}

fn row(at: usize, text: Div, cx: &mut Context<Launcher>) -> AnyElement {
    ui::pressable(("help-topic", at), TOPICS[at].title)
        .justify_start()
        .w_full()
        .gap(px(12.))
        .min_h(px(40.))
        .px(px(15.))
        .rounded(px(11.))
        .hover(|el| el.bg(ui::color::raised()))
        .on_click(cx.listener(move |this, _, _, cx| this.open_topic(at, cx)))
        .child(text.flex_1().min_w_0())
        .child(
            Icon::new(IconName::ChevronRight)
                .size(px(16.))
                .text_color(ui::color::text_muted()),
        )
        .into_any_element()
}

fn paragraph(text: &str) -> Div {
    ui::text(div(), ui::BODY)
        .text_color(ui::color::text_secondary())
        .child(with_labels(text))
}

fn bullet(text: &&'static str) -> Div {
    let dot = div()
        .flex_none()
        .mt(px(8.))
        .size(px(4.))
        .rounded_full()
        .bg(ui::color::text_muted());
    h_flex()
        .items_start()
        .gap(px(10.))
        .child(dot)
        .child(paragraph(text).flex_1().min_w_0())
}

/// The text with the labels between `**` in bold.
fn with_labels(text: &str) -> StyledText {
    let mut plain = String::new();
    let mut labels = Vec::new();
    for (ix, part) in text.split("**").enumerate() {
        let start = plain.len();
        plain.push_str(part);
        if ix % 2 == 1 {
            let style = HighlightStyle {
                font_weight: Some(FontWeight::SEMIBOLD),
                color: Some(ui::color::text()),
                ..Default::default()
            };
            labels.push((start..plain.len(), style));
        }
    }
    StyledText::new(plain).with_highlights(labels)
}
