//! What is asked and answered right now, for the live window. It is only looked
//! at while that window is open, kept nowhere but here, and forgotten when the
//! window closes.

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::{request, system, usage::grouped, watch};

/// Of a text, so that a very long one stays quick to draw. Half goes at once.
const LONGEST_TEXT: usize = 256 << 10;
const LONGEST_QUESTION: usize = 600;
/// Of an answer that comes in one piece.
const LARGEST_ANSWER: usize = 16 << 20;
/// Letters per token until an engine has told how many tokens an answer had.
const USUAL_RATIO: f64 = 3.6;
/// How far back the speed of now looks.
const SPAN: Duration = Duration::from_millis(1_500);

/// A request and its answer, as far as it has come.
#[derive(Clone, Debug)]
pub struct Talk {
    id: u64,
    /// When it came, as "14:03:22".
    pub at: String,
    /// The app, as it calls itself.
    pub app: String,
    /// The id of the model that answers.
    pub model: String,
    pub question: String,
    pub thinking: String,
    pub answer: String,
    began: Instant,
    first: Option<Instant>,
    ended: Option<Instant>,
    /// Letters written so far, of which the texts may have lost some.
    letters: usize,
    ratio: f64,
    /// Tokens, once the engine says how many.
    read: Option<u64>,
    written: Option<u64>,
    pub error: Option<String>,
}

impl Talk {
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn is_over(&self) -> bool {
        self.ended.is_some()
    }

    /// Whether the first of the answer is there.
    pub fn is_writing(&self) -> bool {
        self.first.is_some() && !self.is_over()
    }

    /// Tokens written, which is an estimate until the answer is done.
    pub fn written(&self) -> u64 {
        self.written
            .unwrap_or_else(|| (self.letters as f64 / self.ratio).round() as u64)
    }

    /// How long it took, or has taken until now.
    pub fn taken(&self) -> Duration {
        self.ended.unwrap_or_else(Instant::now) - self.began
    }

    /// Tokens per second over the whole answer.
    pub fn speed(&self) -> Option<f64> {
        let taken = (self.ended.unwrap_or_else(Instant::now) - self.first?).as_secs_f64();
        (taken > 0.05).then(|| self.written() as f64 / taken)
    }

    /// How the request was read, in words.
    pub fn reading(&self) -> String {
        let tokens = |start: &str| match self.read {
            Some(read) => format!("{} tokens {start}", grouped(read)),
            None => capital(start),
        };
        match self.first {
            Some(first) => {
                let taken = (first - self.began).as_secs_f64();
                format!("{} in {taken:.1} s", tokens("read"))
            }
            None if self.is_over() => String::new(),
            None => format!("Reading, {:.1} s", self.taken().as_secs_f64()),
        }
    }

    /// The whole of it in one line, for the log.
    fn summary(&self) -> String {
        if let Some(error) = &self.error {
            return format!("{}: failed. {error}", self.app);
        }
        let mut parts = Vec::new();
        if let Some(read) = self.read {
            parts.push(format!("{} tokens read", grouped(read)));
        }
        let about = if self.written.is_some() { "" } else { "about " };
        let mut written = format!("{about}{} written", grouped(self.written()));
        if let Some(speed) = self.speed() {
            written.push_str(&format!(" at {speed:.0} tokens/s"));
        }
        parts.push(written);
        parts.push(format!("{:.1} s", self.taken().as_secs_f64()));
        format!("{}: {}", self.app, parts.join(", "))
    }

    fn write(&mut self, delta: Delta) {
        let (text, new) = match &delta {
            Delta::Thinking(new) => (&mut self.thinking, new),
            Delta::Answer(new) => (&mut self.answer, new),
        };
        if new.is_empty() {
            return;
        }
        text.push_str(new);
        if text.len() > LONGEST_TEXT {
            let half = text.ceil_char_boundary(text.len() / 2);
            text.drain(..half);
        }
        self.letters += new.chars().count();
        self.first.get_or_insert_with(Instant::now);
    }
}

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    let first = letters.next().map(|c| c.to_ascii_uppercase());
    first.into_iter().chain(letters).collect()
}

/// A line for the log of the server with this model id.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub model: String,
    pub text: String,
}

#[derive(Default)]
struct State {
    next: u64,
    /// Those under way, and the one shown last.
    talks: Vec<Talk>,
    shown: Option<u64>,
    notes: Vec<Note>,
    /// What the last answer had, with that model.
    ratio: Option<f64>,
}

#[derive(Default)]
pub struct Live {
    on: AtomicBool,
    state: Mutex<State>,
}

impl Live {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn is_on(&self) -> bool {
        self.on.load(Relaxed)
    }

    /// Switching it off forgets everything.
    pub fn set(&self, on: bool) {
        self.on.store(on, Relaxed);
        if !on {
            let mut state = self.lock();
            // The numbers go on, as requests under way still have theirs.
            *state = State {
                next: state.next,
                ..State::default()
            };
        }
    }

    /// A request came; `None` for one that has no text for an answer.
    pub fn begin(self: &Arc<Self>, path: &str, head: &str) -> Option<Entry> {
        const ANSWERED: [&str; 3] = ["/completions", "/messages", "/responses"];
        if !self.is_on() || !ANSWERED.iter().any(|end| path.ends_with(end)) {
            return None;
        }
        let mut state = self.lock();
        let id = state.next;
        state.next += 1;
        let ratio = state.ratio.unwrap_or(USUAL_RATIO);
        state.talks.push(Talk {
            id,
            at: system::local_time(),
            app: app_of(request::header(head, "user-agent")),
            model: String::new(),
            question: String::new(),
            thinking: String::new(),
            answer: String::new(),
            began: Instant::now(),
            first: None,
            ended: None,
            letters: 0,
            ratio,
            read: None,
            written: None,
            error: None,
        });
        Some(Entry {
            live: self.clone(),
            id,
            reader: Mutex::default(),
        })
    }

    /// The one to show, and how many more are under way. It stays until its
    /// answer is done, and then the newest takes its place.
    pub fn shown(&self) -> Option<(Talk, usize)> {
        let mut state = self.lock();
        let now = state.shown;
        let stays = |talk: &&Talk| Some(talk.id) == now && !talk.is_over();
        let next = state.talks.iter().find(stays);
        let next = next.or_else(|| state.talks.iter().rfind(|talk| !talk.is_over()));
        // Else the last one, also if it came and went between two looks.
        let next = next.or_else(|| state.talks.last())?.id;
        state.shown = Some(next);
        state
            .talks
            .retain(|talk| talk.id == next || !talk.is_over());
        let under_way = state.talks.iter().filter(|t| t.id != next).count();
        let talk = state.talks.iter().find(|talk| talk.id == next)?;
        Some((talk.clone(), under_way))
    }

    /// The lines for the logs since the last time.
    pub fn take_notes(&self) -> Vec<Note> {
        std::mem::take(&mut self.lock().notes)
    }
}

/// A request under way.
pub struct Entry {
    live: Arc<Live>,
    id: u64,
    reader: Mutex<Reader>,
}

impl Entry {
    /// Change what is kept, unless the window was closed since.
    fn on(&self, change: impl FnOnce(&mut Talk) -> Option<String>) {
        let mut state = self.live.lock();
        let Some(own) = state.talks.iter_mut().find(|own| own.id == self.id) else {
            return;
        };
        if let Some(text) = change(own) {
            let model = own.model.clone();
            state.notes.push(Note { model, text });
        }
    }

    pub fn is_for(&self, model: &str, body: &[u8]) {
        let question = question_in(body);
        self.on(|own| {
            own.model = model.into();
            own.question = question;
            Some(format!("{}: asked", own.app))
        });
    }

    /// This app answered it by itself.
    pub fn refused(&self, why: &str) {
        self.on(|own| {
            own.error = Some(why.into());
            None
        });
    }

    /// A piece of the answer.
    pub fn got(&self, bytes: &[u8]) {
        let mut reader = self.reader.lock().unwrap_or_else(PoisonError::into_inner);
        let events = reader.read(bytes);
        if !events.is_empty() {
            self.on(|own| {
                events.iter().for_each(|event| take(own, event));
                None
            });
        }
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        let reader = self
            .reader
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        let last = reader.finish();
        let mut ratio = None;
        self.on(|own| {
            match last {
                Some(Ok(event)) => take(own, &event),
                Some(Err(why)) if own.error.is_none() => own.error = Some(why),
                _ => {}
            }
            own.ended = Some(Instant::now());
            ratio = own
                .written
                .filter(|written| *written >= 20 && own.letters > 0)
                .map(|written| own.letters as f64 / written as f64);
            Some(own.summary())
        });
        if ratio.is_some() && self.live.is_on() {
            self.live.lock().ratio = ratio;
        }
    }
}

enum Delta {
    Thinking(String),
    Answer(String),
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(String::from)
}

/// Take what an event of a stream, or a whole answer, says.
fn take(own: &mut Talk, event: &Value) {
    for delta in deltas(event) {
        own.write(delta);
    }
    let error = &event["error"];
    let is_late = event["type"] == "error" || error.is_object();
    if is_late && own.error.is_none() {
        own.error = Some(text(&error["message"]).unwrap_or_else(|| "It gave no reason".into()));
    }
    // OpenAI's two kinds, and Anthropic's first and last event.
    for usage in [
        &event["usage"],
        &event["response"]["usage"],
        &event["message"]["usage"],
    ] {
        let count = |keys: [&str; 2]| keys.iter().find_map(|key| usage[*key].as_u64());
        let cached = usage["cache_read_input_tokens"].as_u64().unwrap_or(0)
            + usage["cache_creation_input_tokens"].as_u64().unwrap_or(0);
        if let Some(read) = count(["prompt_tokens", "input_tokens"]).filter(|read| *read > 0) {
            own.read = Some(read + cached);
        }
        // The first event of Anthropic's has a count that is not one yet.
        let is_first = event["type"] == "message_start" || event["type"] == "response.created";
        if let Some(written) = count(["completion_tokens", "output_tokens"])
            && !is_first
            && written > 0
        {
            own.written = Some(written);
        }
    }
}

fn deltas(event: &Value) -> Vec<Delta> {
    use Delta::{Answer, Thinking};
    let mut found = Vec::new();
    let add = |found: &mut Vec<Delta>, what: fn(String) -> Delta, value: &Value| {
        found.extend(text(value).map(what));
    };
    // OpenAI's chat, in pieces or as a whole, and its older completions.
    if let Some(choice) = event["choices"].get(0) {
        add(&mut found, Answer, &choice["text"]);
        for part in [&choice["delta"], &choice["message"]] {
            add(&mut found, Thinking, &part["reasoning_content"]);
            // Some engines send both names with the same text.
            if part["reasoning_content"].is_null() {
                add(&mut found, Thinking, &part["reasoning"]);
            }
            add(&mut found, Answer, &part["content"]);
            for call in part["tool_calls"].as_array().into_iter().flatten() {
                let call = &call["function"];
                if let Some(name) = call["name"].as_str().filter(|name| !name.is_empty()) {
                    found.push(Answer(format!("\n{name} ")));
                }
                found.extend(text(&call["arguments"]).map(Answer));
            }
        }
        return found;
    }
    match event["type"].as_str() {
        // Anthropic's.
        Some("content_block_start") if event["content_block"]["type"] == "tool_use" => {
            let name = event["content_block"]["name"].as_str().unwrap_or_default();
            found.push(Answer(format!("\n{name} ")));
        }
        Some("content_block_delta") => {
            let delta = &event["delta"];
            add(&mut found, Thinking, &delta["thinking"]);
            add(&mut found, Answer, &delta["text"]);
            add(&mut found, Answer, &delta["partial_json"]);
        }
        Some("message") => {
            for part in event["content"].as_array().into_iter().flatten() {
                add(&mut found, Thinking, &part["thinking"]);
                add(&mut found, Answer, &part["text"]);
                if part["type"] == "tool_use" {
                    let name = part["name"].as_str().unwrap_or_default();
                    found.push(Answer(format!("\n{name} {}", part["input"])));
                }
            }
        }
        // OpenAI's responses.
        Some("response.output_text.delta" | "response.function_call_arguments.delta") => {
            add(&mut found, Answer, &event["delta"]);
        }
        Some("response.output_item.added") if event["item"]["type"] == "function_call" => {
            let name = event["item"]["name"].as_str().unwrap_or_default();
            found.push(Answer(format!("\n{name} ")));
        }
        Some("response.reasoning_text.delta" | "response.reasoning_summary_text.delta") => {
            add(&mut found, Thinking, &event["delta"]);
        }
        None if event["object"] == "response" => {
            for item in event["output"].as_array().into_iter().flatten() {
                for part in item["content"].as_array().into_iter().flatten() {
                    add(&mut found, Answer, &part["text"]);
                }
            }
        }
        _ => {}
    }
    found
}

/// The last thing that the user wrote, from any kind of request.
fn question_in(body: &[u8]) -> String {
    let Ok(body) = serde_json::from_slice::<Value>(body) else {
        return String::new();
    };
    let said = |content: &Value| -> Option<String> {
        let parts = match content {
            Value::String(text) => vec![text.as_str()],
            Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect(),
            _ => Vec::new(),
        };
        // Coding tools add notes of their own in tags around what was typed.
        let typed = |part: &&&str| !part.trim().is_empty() && !part.trim_start().starts_with('<');
        parts.iter().rfind(typed).map(|part| part.trim().into())
    };
    let messages = [&body["messages"], &body["input"]];
    let messages = messages.into_iter().find_map(Value::as_array);
    let last = messages.and_then(|messages| {
        let by_user = messages.iter().filter(|message| message["role"] == "user");
        by_user.rev().find_map(|message| said(&message["content"]))
    });
    let question = last
        .or_else(|| said(&body["prompt"]))
        .or_else(|| said(&body["input"]))
        .unwrap_or_default();
    let words: Vec<&str> = question.split_whitespace().collect();
    words.join(" ").chars().take(LONGEST_QUESTION).collect()
}

/// The first name in a user agent, such as "opencode/1.4 …".
fn app_of(agent: Option<&str>) -> String {
    let name = agent.unwrap_or_default().split(['/', ' ']).next();
    match name.unwrap_or_default() {
        "" => "An app".into(),
        // The app's own tests.
        "ureq" => "Model Launcher".into(),
        name => name.chars().take(40).collect(),
    }
}

/// Takes the answer apart as it comes.
#[derive(Default)]
struct Reader {
    head: Vec<u8>,
    body: Option<Body>,
}

struct Body {
    is_ok: bool,
    is_stream: bool,
    chunks: Option<Chunks>,
    /// What has come of a line, or of the whole answer.
    rest: Vec<u8>,
}

impl Reader {
    /// The events that `bytes` complete.
    fn read(&mut self, bytes: &[u8]) -> Vec<Value> {
        let Some(body) = &mut self.body else {
            self.head.extend_from_slice(bytes);
            let end = self.head.windows(4).position(|four| four == b"\r\n\r\n");
            let Some(end) = end else {
                return Vec::new();
            };
            let after = self.head.split_off(end + 4);
            let head = String::from_utf8_lossy(&std::mem::take(&mut self.head)).into_owned();
            let says = |name, what: &str| {
                request::header(&head, name)
                    .is_some_and(|value| value.to_ascii_lowercase().contains(what))
            };
            let status = head.split(' ').nth(1).unwrap_or_default();
            self.body = Some(Body {
                is_ok: status.starts_with('2'),
                is_stream: says("content-type", "event-stream"),
                chunks: says("transfer-encoding", "chunked").then(Chunks::default),
                rest: Vec::new(),
            });
            return self.read(&after);
        };
        let from = body.rest.len();
        match &mut body.chunks {
            Some(chunks) => chunks.read(bytes, &mut body.rest),
            None => body.rest.extend_from_slice(bytes),
        }
        if !body.is_stream {
            body.rest.truncate(LARGEST_ANSWER);
            return Vec::new();
        }
        let Some(end) = body.rest[from..].iter().rposition(|byte| *byte == b'\n') else {
            return Vec::new();
        };
        let lines: Vec<u8> = body.rest.drain(..=from + end).collect();
        lines
            .split(|byte| *byte == b'\n')
            .filter_map(|line| serde_json::from_slice(line.strip_prefix(b"data:")?).ok())
            .collect()
    }

    /// An answer that came as a whole, or why there was none.
    fn finish(&mut self) -> Option<Result<Value, String>> {
        let Some(body) = self.body.take() else {
            return Some(Err("It ended without an answer".into()));
        };
        if !body.is_ok {
            return Some(Err(watch::error_in(&String::from_utf8_lossy(&body.rest))));
        }
        if body.is_stream {
            return None;
        }
        serde_json::from_slice(&body.rest).ok().map(Ok)
    }
}

/// Takes HTTP's chunks apart: a size, a line's end, the bytes, a line's end.
#[derive(Default)]
struct Chunks {
    /// Bytes to come of the chunk.
    left: usize,
    size: Vec<u8>,
}

impl Chunks {
    fn read(&mut self, mut bytes: &[u8], into: &mut Vec<u8>) {
        while !bytes.is_empty() {
            if self.left > 0 {
                let (now, after) = bytes.split_at(self.left.min(bytes.len()));
                into.extend_from_slice(now);
                self.left -= now.len();
                bytes = after;
                continue;
            }
            let byte = bytes[0];
            bytes = &bytes[1..];
            if byte != b'\n' {
                self.size.push(byte);
                continue;
            }
            // Empty for the end of the chunk before.
            let size = String::from_utf8_lossy(&std::mem::take(&mut self.size)).into_owned();
            let size = size.split(';').next().unwrap_or_default().trim();
            self.left = usize::from_str_radix(size, 16).unwrap_or(0);
        }
    }
}

/// The speed of now, from how many tokens there were at each look.
#[derive(Default)]
pub struct Pace(VecDeque<(Instant, u64)>);

impl Pace {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Tokens per second, now that there are `tokens`.
    pub fn look(&mut self, now: Instant, tokens: u64) -> f64 {
        self.0.push_back((now, tokens));
        while self.0.len() > 2 && now - self.0[1].0 >= SPAN {
            self.0.pop_front();
        }
        let (since, before) = self.0[0];
        let taken = (now - since).as_secs_f64();
        if taken < 0.05 {
            return 0.;
        }
        tokens.saturating_sub(before) as f64 / taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live() -> Arc<Live> {
        let live = Arc::<Live>::default();
        live.set(true);
        live
    }

    fn answered(path: &str, pieces: &[&[u8]]) -> (Talk, Vec<Note>) {
        let live = live();
        let entry = live.begin(path, "POST / HTTP/1.1\r\nUser-Agent: zed/1.2 x");
        let entry = entry.unwrap();
        entry.is_for("m", b"{}");
        pieces.iter().for_each(|piece| entry.got(piece));
        drop(entry);
        (live.shown().unwrap().0, live.take_notes())
    }

    #[test]
    fn nothing_is_kept_unless_the_window_is_open() {
        let live = Arc::<Live>::default();
        assert!(live.begin("/v1/chat/completions", "").is_none());
        live.set(true);
        assert!(live.begin("/v1/embeddings", "").is_none());
        let entry = live.begin("/v1/chat/completions", "").unwrap();
        entry.is_for("m", br#"{"messages":[{"role":"user","content":"secret"}]}"#);
        assert_eq!(live.shown().unwrap().0.question, "secret");
        live.set(false);
        // What still comes for it goes nowhere.
        entry.got(b"HTTP/1.1 200 OK\r\n\r\n{}");
        drop(entry);
        assert!(live.shown().is_none() && live.take_notes().is_empty());
        assert_eq!(live.lock().talks.len(), 0);
    }

    #[test]
    fn a_stream_is_read_however_it_is_cut() {
        let events = concat!(
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"Hm\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Yes, é\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"function\":{\"name\":\"read\",\"arguments\":\"{}\"}}]}}]}\n\n",
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":1234,\"completion_tokens\":7}}\n\n",
            "data: [DONE]\n\n",
        );
        let (one, two) = events.as_bytes().split_at(90);
        let mut whole =
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n"
                .to_vec();
        for part in [one, two] {
            whole.extend(format!("{:x}\r\n", part.len()).bytes());
            whole.extend(part);
            whole.extend(b"\r\n");
        }
        whole.extend(b"0\r\n\r\n");
        for size in [1, 7, 4096] {
            let pieces: Vec<&[u8]> = whole.chunks(size).collect();
            let (talk, notes) = answered("/v1/chat/completions", &pieces);
            assert_eq!(talk.thinking, "Hm");
            assert_eq!(talk.answer, "Yes, é\nread {}");
            assert_eq!((talk.read, talk.written()), (Some(1234), 7));
            assert_eq!(notes[0].text, "zed: asked");
            assert!(
                notes[1]
                    .text
                    .starts_with("zed: 1,234 tokens read, 7 written")
            );
        }
    }

    #[test]
    fn anthropics_and_openais_other_streams_are_read() {
        let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n";
        let events = concat!(
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":10,\"cache_read_input_tokens\":90,\"output_tokens\":1}}}\n\n",
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"a\"}}\n\n",
            "data: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"b\"}}\n\n",
            "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":5}}\n\n",
        );
        let (talk, _) = answered("/v1/messages", &[head.as_bytes(), events.as_bytes()]);
        assert_eq!((&*talk.thinking, &*talk.answer), ("a", "b"));
        assert_eq!((talk.read, talk.written), (Some(100), Some(5)));

        let events = concat!(
            "data: {\"type\":\"response.reasoning_text.delta\",\"delta\":\"a\"}\n\n",
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"b\"}\n\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":3,\"output_tokens\":4}}}\n\n",
        );
        let (talk, _) = answered("/v1/responses", &[head.as_bytes(), events.as_bytes()]);
        assert_eq!((&*talk.thinking, &*talk.answer), ("a", "b"));
        assert_eq!((talk.read, talk.written), (Some(3), Some(4)));
    }

    #[test]
    fn an_answer_in_one_piece_and_an_error_are_read() {
        let whole = "HTTP/1.1 200 OK\r\n\r\n{\"choices\":[{\"message\":{\"content\":\"Hi\"}}],\"usage\":{\"prompt_tokens\":2,\"completion_tokens\":1}}";
        let (talk, _) = answered("/v1/chat/completions", &[whole.as_bytes()]);
        assert_eq!((&*talk.answer, talk.written()), ("Hi", 1));

        let bad = "HTTP/1.1 400 Bad Request\r\n\r\n{\"error\":{\"message\":\"Too long\"}}";
        let (talk, notes) = answered("/v1/chat/completions", &[bad.as_bytes()]);
        assert_eq!(talk.error.as_deref(), Some("Too long"));
        assert_eq!(notes[1].text, "zed: failed. Too long");
        let (talk, _) = answered("/v1/chat/completions", &[]);
        assert!(talk.error.unwrap().contains("without an answer"));
    }

    #[test]
    fn the_question_is_what_the_user_typed_last() {
        let question = |body: &str| question_in(body.as_bytes());
        let agent = r#"{"messages":[{"role":"system","content":"s"},
            {"role":"user","content":[{"type":"text","text":"<note>x</note>"},{"type":"text","text":"Fix\n it"}]},
            {"role":"assistant","content":"ok"},
            {"role":"user","content":[{"type":"tool_result","content":"y"}]}]}"#;
        assert_eq!(question(agent), "Fix it");
        assert_eq!(question(r#"{"input":"Why?"}"#), "Why?");
        assert_eq!(question(r#"{"prompt":"Once"}"#), "Once");
        assert_eq!(question("no json"), "");
    }

    #[test]
    fn one_stays_until_it_is_done() {
        let live = live();
        let first = live.begin("/v1/messages", "").unwrap();
        assert_eq!(live.shown().unwrap().0.id, 0);
        let second = live.begin("/v1/messages", "").unwrap();
        let (talk, more) = live.shown().unwrap();
        assert_eq!((talk.id, more), (0, 1));
        drop(first);
        let (talk, more) = live.shown().unwrap();
        assert_eq!((talk.id, more), (1, 0));
        drop(second);
        assert!(live.shown().unwrap().0.is_over());
    }

    #[test]
    fn the_pace_is_that_of_the_last_moment() {
        let mut pace = Pace::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert_eq!(pace.look(at(0), 0), 0.);
        assert_eq!(pace.look(at(1_000), 100), 100.);
        for step in 1..=20 {
            pace.look(at(1_000 + step * 100), 100 + step * 20);
        }
        let now = pace.look(at(3_100), 520);
        assert!((190. ..210.).contains(&now), "{now}");
    }

    #[test]
    fn numbers_have_commas() {
        let texts = [7, 512, 3_412, 1_048_576].map(grouped);
        assert_eq!(texts, ["7", "512", "3,412", "1,048,576"]);
    }
}
