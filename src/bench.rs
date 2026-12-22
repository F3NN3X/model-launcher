//! The speed test: one long prompt and a long answer, the same for every
//! preset, so that their numbers can be compared.

use std::{
    io::{BufRead as _, BufReader},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const LIMIT: Duration = Duration::from_secs(300);
/// Enough lines for about 8,000 tokens.
const LINES: usize = 400;
const ANSWER: u32 = 600;
/// The shortest context that both fit in, however a model counts its tokens.
pub const CONTEXT: u32 = 16_384;

/// What a test of a preset found.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Speed {
    /// Tokens of the prompt read per second.
    pub read: f32,
    /// Tokens of the answer written per second.
    pub write: f32,
    /// Video memory in use then, by everything on the card.
    pub vram_gib: Option<f32>,
    /// Which settings it was measured with; see `Preset::settings_id`.
    pub settings: String,
}

/// It is repeated this often, as the numbers differ each time, unless the first
/// ones took so long that the user would wait for minutes.
const ROUNDS: usize = 5;
const PATIENCE: Duration = Duration::from_secs(15);

/// Tokens read and written per second by the server at `url`, which
/// serves it as `model`.
pub fn run(url: &str, model: &str) -> Result<(f32, f32)> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(LIMIT))
        .build()
        .into();
    let ask = |prompt: &str, answer: u32| {
        let body = json!({
            "model": model,
            "messages": [{ "role": "user", "content": prompt }],
            "max_tokens": answer,
            "temperature": 0,
            "stream": true,
            "stream_options": { "include_usage": true },
        });
        agent
            .post(format!("{url}/v1/chat/completions"))
            .header("Content-Type", "application/json")
            .send(body.to_string())
            .context("ask the model")
    };
    // The first request after a start sets things up, which is not counted.
    ask("Hello", 16)?.body_mut().read_to_string()?;
    let began = Instant::now();
    let mut found = vec![measure(|| ask(&prompt(), ANSWER))?];
    while found.len() < ROUNDS && began.elapsed() < PATIENCE {
        found.push(measure(|| ask(&prompt(), ANSWER))?);
    }
    let (read, write): (Vec<f32>, Vec<f32>) = found.into_iter().unzip();
    Ok((middle(read), middle(write)))
}

fn middle(mut all: Vec<f32>) -> f32 {
    all.sort_by(f32::total_cmp);
    all[all.len() / 2]
}

/// The speeds of one answer, which `ask` begins.
fn measure(ask: impl FnOnce() -> Result<ureq::http::Response<ureq::Body>>) -> Result<(f32, f32)> {
    let started = Instant::now();
    let answer = ask()?;
    let mut first = None;
    let mut last = started;
    let mut usage = None;
    for line in BufReader::new(answer.into_body().into_reader()).lines() {
        let line = line.context("read the answer")?;
        let Some(event) = line.strip_prefix("data:") else {
            continue;
        };
        let Ok(event) = serde_json::from_str::<Value>(event) else {
            continue;
        };
        if has_text(&event) {
            last = Instant::now();
            first.get_or_insert(last);
        }
        if let Some(counts) = counts(&event) {
            usage = Some(counts);
        }
    }
    let first = first.context("The model gave no answer")?;
    let (read, written) = usage.context("The server did not say how many tokens there were")?;
    speeds(read, written, first - started, last - first)
}

fn speeds(read: u64, written: u64, reading: Duration, writing: Duration) -> Result<(f32, f32)> {
    // Fewer say more about the start than about the speed.
    ensure!(
        written >= 50 && !writing.is_zero() && !reading.is_zero(),
        "The answer was too short to measure"
    );
    Ok((
        read as f32 / reading.as_secs_f32(),
        // The first one came with the reading.
        (written - 1) as f32 / writing.as_secs_f32(),
    ))
}

/// Whether the event carries a part of the answer, or of the thinking before.
fn has_text(event: &Value) -> bool {
    let delta = &event["choices"][0]["delta"];
    ["content", "reasoning_content", "reasoning"]
        .iter()
        .any(|part| delta[part].as_str().is_some_and(|text| !text.is_empty()))
}

/// The tokens of the prompt and of the answer.
fn counts(event: &Value) -> Option<(u64, u64)> {
    let usage = &event["usage"];
    Some((
        usage["prompt_tokens"].as_u64()?,
        usage["completion_tokens"].as_u64()?,
    ))
}

/// A log of about 8,000 tokens in which nothing stands out. It starts with the
/// time, so that nothing of it is in the engine's cache.
pub fn log() -> Vec<String> {
    const THINGS: [&str; 7] = [
        "lantern", "harbour", "ledger", "orchard", "signal", "kettle", "atlas",
    ];
    const DEEDS: [&str; 5] = [
        "was moved",
        "was counted",
        "was repaired",
        "was painted",
        "went missing",
    ];
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_nanos());
    let entries = (0..LINES).map(|ix| {
        let (thing, deed) = (THINGS[ix * 3 % THINGS.len()], DEEDS[ix * 2 % DEEDS.len()]);
        format!(
            "Entry {ix}: the {thing} in room {} {deed} at hour {}.\n",
            ix * 37 % 211,
            ix * 5 % 24
        )
    });
    std::iter::once(format!("Log {now}.\n"))
        .chain(entries)
        .collect()
}

fn prompt() -> String {
    let mut text = log().concat();
    text.push_str(
        "\nWrite a Python program that reads this log and counts the entries for each thing, with comments. Then explain in detail how it works.",
    );
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_timed_from_their_first_text() {
        let event = |json: &str| serde_json::from_str::<Value>(json).unwrap();
        assert!(!has_text(&event(
            r#"{"choices":[{"delta":{"role":"assistant","content":""}}]}"#
        )));
        assert!(has_text(&event(
            r#"{"choices":[{"delta":{"reasoning_content":"So"}}]}"#
        )));
        let end = event(r#"{"choices":[],"usage":{"prompt_tokens":8000,"completion_tokens":601}}"#);
        assert!(!has_text(&end));
        assert_eq!(counts(&end), Some((8000, 601)));
        let second = Duration::from_secs(1);
        assert_eq!(
            speeds(8000, 601, second * 2, second * 4).unwrap(),
            (4000., 150.)
        );
        assert!(speeds(8000, 3, second, second).is_err());
        assert_eq!(middle(vec![9., 1., 5.]), 5.);
    }
}
