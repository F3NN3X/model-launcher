//! What the last requests were like: how large, how long and whether they went
//! well. For finding out why an app is slow or fails. It is only looked at while
//! the user has it switched on, and kept nowhere but here. What was asked and
//! answered is not kept, except for the words of an error.

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

use crate::system;

const KEPT: usize = 50;
/// The start of an answer has its status and an error, the end the counts.
const START: usize = 8 << 10;
const END: usize = 16 << 10;
const LONGEST_ERROR: usize = 300;

#[derive(Clone, Debug)]
pub struct Seen {
    id: u64,
    /// When it came, as "14:03:22".
    pub at: String,
    pub path: String,
    /// The name that it asked for, and the model that it went to.
    pub asked: Option<String>,
    pub model: String,
    /// Bytes of the request and of the answer.
    pub sent: usize,
    pub got: usize,
    pub status: Option<u16>,
    began: Instant,
    /// Until the first of the answer, and until its end.
    pub first: Option<Duration>,
    pub total: Option<Duration>,
    /// Tokens read and written, where the answer says so.
    pub tokens: (Option<u64>, Option<u64>),
    /// It ended at the limit that the app or the context gave.
    pub is_cut: bool,
    pub error: Option<String>,
}

impl Seen {
    /// How long it took, or has taken until now.
    pub fn taken(&self) -> Duration {
        self.total.unwrap_or_else(|| self.began.elapsed())
    }

    pub fn is_bad(&self) -> bool {
        self.error.is_some() || self.status.is_some_and(|status| status >= 400)
    }
}

#[derive(Default)]
pub struct Watch {
    on: AtomicBool,
    seen: Mutex<(u64, VecDeque<Seen>)>,
}

impl Watch {
    pub fn is_on(&self) -> bool {
        self.on.load(Relaxed)
    }

    pub fn set(&self, on: bool) {
        self.on.store(on, Relaxed);
    }

    fn lock(&self) -> MutexGuard<'_, (u64, VecDeque<Seen>)> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn clear(&self) {
        self.lock().1.clear();
    }

    /// The newest first.
    pub fn all(&self) -> Vec<Seen> {
        self.lock().1.iter().rev().cloned().collect()
    }

    /// Look at a request for as long as the entry lives.
    pub fn begin(self: &Arc<Self>, path: &str) -> Entry {
        let mut seen = self.lock();
        seen.0 += 1;
        let id = seen.0;
        if seen.1.len() == KEPT {
            seen.1.pop_front();
        }
        seen.1.push_back(Seen {
            id,
            at: system::local_time(),
            path: path.into(),
            asked: None,
            model: String::new(),
            sent: 0,
            got: 0,
            status: None,
            began: Instant::now(),
            first: None,
            total: None,
            tokens: (None, None),
            is_cut: false,
            error: None,
        });
        drop(seen);
        Entry {
            watch: self.clone(),
            id,
            answer: Mutex::default(),
        }
    }
}

/// The parts of an answer that are looked into when it has ended.
#[derive(Default)]
struct Answer {
    start: Vec<u8>,
    end: Vec<u8>,
}

pub struct Entry {
    watch: Arc<Watch>,
    id: u64,
    answer: Mutex<Answer>,
}

impl Entry {
    /// Change what is kept, unless newer requests have taken its place.
    fn on(&self, change: impl FnOnce(&mut Seen)) {
        let mut seen = self.watch.lock();
        if let Some(own) = seen.1.iter_mut().find(|own| own.id == self.id) {
            change(own);
        }
    }

    pub fn is_for(&self, asked: Option<String>, model: &str, sent: usize) {
        self.on(|own| {
            own.asked = asked;
            own.model = model.into();
            own.sent = sent;
        });
    }

    /// This app answered it by itself.
    pub fn refused(&self, status: &str, why: &str) {
        self.on(|own| {
            own.status = status.get(..3).and_then(|status| status.parse().ok());
            own.error = Some(why.into());
        });
    }

    /// A piece of the answer.
    pub fn got(&self, bytes: &[u8]) {
        let mut answer = self.answer.lock().unwrap_or_else(PoisonError::into_inner);
        let had_text = text_of(&answer.start).is_some();
        let room = START.saturating_sub(answer.start.len()).min(bytes.len());
        answer.start.extend_from_slice(&bytes[..room]);
        answer.end.extend_from_slice(&bytes[room..]);
        let surplus = answer.end.len().saturating_sub(END);
        answer.end.drain(..surplus);
        let status = status_of(&answer.start);
        let has_text = !had_text && text_of(&answer.start).is_some();
        self.on(|own| {
            own.got += bytes.len();
            own.status = status.or(own.status);
            if has_text {
                own.first.get_or_insert(own.began.elapsed());
            }
        });
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        let answer = self
            .answer
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        let all = [&answer.start[..], &answer.end[..]].concat();
        let text = String::from_utf8_lossy(text_of(&all).unwrap_or_default()).into_owned();
        let mut seen = self.watch.lock();
        let Some(own) = seen.1.iter_mut().find(|own| own.id == self.id) else {
            return;
        };
        own.total = Some(own.began.elapsed());
        own.tokens = (
            number(&text, "prompt_tokens").or_else(|| number(&text, "input_tokens")),
            number(&text, "completion_tokens").or_else(|| number(&text, "output_tokens")),
        );
        let ended = |key, how| last_value(&text, key).is_some_and(|rest| rest.starts_with(how));
        own.is_cut = ended("finish_reason", "\"length\"") || ended("stop_reason", "\"max_tokens\"");
        let is_bad = own.status.is_some_and(|status| status >= 400);
        if own.error.is_none() && is_bad {
            own.error = Some(error_in(&text));
        } else if own.error.is_none()
            && let Some(error) = late_error(&text)
        {
            own.error = Some(error_in(&error));
        } else if own.status.is_none() && own.error.is_none() {
            own.error = Some("It ended without an answer".into());
        }
    }
}

/// What comes after the head of an answer, once there is some.
fn text_of(answer: &[u8]) -> Option<&[u8]> {
    let end = answer.windows(4).position(|four| four == b"\r\n\r\n")? + 4;
    Some(&answer[end..]).filter(|text| !text.is_empty())
}

/// From a line such as "HTTP/1.1 200 OK".
fn status_of(answer: &[u8]) -> Option<u16> {
    let status = answer.strip_prefix(b"HTTP/1.")?.get(2..5)?;
    std::str::from_utf8(status).ok()?.parse().ok()
}

/// What follows the last `key` in JSON of which a part may be missing.
fn last_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let key = format!("\"{key}\"");
    let rest = text[text.rfind(&key)? + key.len()..].trim_start();
    Some(rest.strip_prefix(':')?.trim_start())
}

fn number(text: &str, key: &str) -> Option<u64> {
    let rest = last_value(text, key)?;
    let end = rest.find(|c: char| !c.is_ascii_digit());
    rest[..end.unwrap_or(rest.len())].parse().ok()
}

/// An error in an answer that began well: an event of its own, and not what the
/// model writes about one.
fn late_error(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let line = line.strip_prefix("data:").unwrap_or(line);
        let event: serde_json::Value = serde_json::from_str(line).ok()?;
        let error = event.get("error").filter(|error| error.is_object())?;
        Some(error.to_string())
    })
}

/// The words of an error, or else the start of what came.
pub fn error_in(text: &str) -> String {
    let message = last_value(text, "message").and_then(|rest| {
        let mut values = serde_json::Deserializer::from_str(rest).into_iter::<String>();
        values.next()?.ok()
    });
    let message = message.unwrap_or_else(|| text.trim().to_string());
    match message.is_empty() {
        true => "It gave no reason".into(),
        false => message.chars().take(LONGEST_ERROR).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(pieces: &[&str]) -> Seen {
        let watch = Arc::<Watch>::default();
        let entry = watch.begin("/v1/x");
        entry.is_for(Some("gpt".into()), "mine", 9);
        for piece in pieces {
            entry.got(piece.as_bytes());
        }
        assert!(watch.all()[0].total.is_none());
        drop(entry);
        watch.all().remove(0)
    }

    #[test]
    fn an_answer_tells_how_it_went() {
        let good = seen(&[
            "HTTP/1.1 200 OK\r\n",
            "\r\n",
            "data: {\"choices\":[{\"finish_reason\":\"stop\"}]}\n",
            "data: {\"usage\":{\"prompt_tokens\": 1200,\"completion_tokens\":34}}\n",
        ]);
        assert_eq!(
            (good.status, good.tokens),
            (Some(200), (Some(1200), Some(34)))
        );
        assert!(!good.is_bad() && !good.is_cut && good.first.is_some());
        assert_eq!(
            (good.asked.as_deref(), good.model.as_str()),
            (Some("gpt"), "mine")
        );

        let claude = "HTTP/1.1 200 OK\r\n\r\n{\"input_tokens\":7} {\"stop_reason\":\"max_tokens\",\"output_tokens\":5}";
        let cut = seen(&[claude]);
        assert!(cut.is_cut && cut.tokens == (Some(7), Some(5)));

        let bad = seen(&[
            "HTTP/1.1 400 Bad Request\r\n\r\n{\"error\":{\"message\":\"too \\\"long\\\"\"}}",
        ]);
        assert_eq!(bad.error.as_deref(), Some("too \"long\""));
        assert!(seen(&[]).error.is_some());
        // Broken off in the middle, with the status that all went well until then.
        let late =
            seen(&["HTTP/1.1 200 OK\r\n\r\ndata: {\"error\": {\"message\":\"out of memory\"}}"]);
        assert!(late.is_bad() && late.error.unwrap() == "out of memory");
        // The model only writes about one.
        let tool =
            seen(&["HTTP/1.1 200 OK\r\n\r\n{\"input\":{\"error\": {\"message\":\"secret\"}}}"]);
        assert!(!tool.is_bad());
    }

    #[test]
    fn only_the_newest_and_the_ends_of_long_ones_are_kept() {
        let watch = Arc::<Watch>::default();
        for n in 0..KEPT + 3 {
            let entry = watch.begin(&n.to_string());
            entry.refused("503 Service Unavailable", "no");
        }
        let all = watch.all();
        assert_eq!((all.len(), all[0].path.as_str()), (KEPT, "52"));
        assert_eq!(all[0].status, Some(503));

        let entry = watch.begin("long");
        entry.got(b"HTTP/1.1 200 OK\r\n\r\n");
        for _ in 0..100 {
            entry.got(&[b' '; 4 << 10]);
        }
        entry.got(b"\"completion_tokens\":8}");
        assert!(entry.answer.lock().unwrap().end.len() <= END);
        drop(entry);
        assert_eq!(watch.all()[0].tokens.1, Some(8));
    }
}
