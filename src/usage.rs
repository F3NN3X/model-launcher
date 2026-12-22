//! How much the models were used: numbers per day and preset, read from the
//! lines the engines log when a request is done. Nothing of what was asked or
//! answered is kept.

use std::{collections::BTreeMap, fs, path::PathBuf};

use serde::{Deserialize, Serialize};

use crate::{files, system};

/// Older days are forgotten.
const KEPT_DAYS: i64 = 400;

/// What a request took.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Request {
    pub prompt: u64,
    /// Of the prompt, those the engine still had.
    pub cached: u64,
    pub written: u64,
    /// Tokens written per second, where it was long enough to tell.
    pub speed: Option<f64>,
}

/// A request's closing line: Basalt's
/// `[server] s1 done  pp=8843/0c 0.4s 24591t/s  tg=600 582.3t/s …`, or ninfer's
/// `… req#1 done | … | prompt 60 | output 80 | cache 0 (0.0%) | … | decode 65.9 tok/s`.
pub fn read_line(line: &str) -> Option<Request> {
    if let Some((_, rest)) = line.split_once(" done  pp=") {
        let mut groups = rest.split("  ");
        let (prompt, cached) = groups.next()?.split_whitespace().next()?.split_once('/')?;
        let mut answer = groups.next()?.strip_prefix("tg=")?.split_whitespace();
        return Some(Request {
            prompt: number(prompt)?,
            cached: number(cached.strip_suffix('c')?)?,
            written: number(answer.next()?)?,
            speed: answer
                .next()
                .and_then(|speed| speed.strip_suffix("t/s")?.parse().ok()),
        });
    }
    let (start, rest) = line.split_once(" done | ")?;
    start.rsplit(' ').next()?.strip_prefix("req#")?;
    // "output limit" says why it ended, and "output 80" how long it was.
    let part = |name: &str| {
        rest.split(" | ").find_map(|part| {
            let value = part.trim().strip_prefix(name)?.split_whitespace().next()?;
            value.replace(',', "").parse::<f64>().ok()
        })
    };
    Some(Request {
        prompt: part("prompt ")? as u64,
        cached: part("cache ").unwrap_or(0.) as u64,
        written: part("output ")? as u64,
        speed: part("decode "),
    })
}

fn number(text: &str) -> Option<u64> {
    text.replace(',', "").parse().ok()
}

/// The sum of requests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sum {
    pub requests: u64,
    pub prompt: u64,
    pub cached: u64,
    pub written: u64,
    /// The seconds that writing took, and the tokens written in them.
    timed_seconds: f64,
    timed_tokens: u64,
}

impl Sum {
    fn add(&mut self, other: &Self) {
        self.requests += other.requests;
        self.prompt += other.prompt;
        self.cached += other.cached;
        self.written += other.written;
        self.timed_seconds += other.timed_seconds;
        self.timed_tokens += other.timed_tokens;
    }

    /// Tokens written per second, over all that was timed.
    pub fn speed(&self) -> Option<f64> {
        (self.timed_seconds > 0.).then(|| self.timed_tokens as f64 / self.timed_seconds)
    }
}

impl From<Request> for Sum {
    fn from(request: Request) -> Self {
        let speed = request.speed.filter(|speed| *speed > 0.);
        Self {
            requests: 1,
            prompt: request.prompt,
            cached: request.cached,
            written: request.written,
            timed_seconds: speed.map_or(0., |speed| request.written as f64 / speed),
            timed_tokens: speed.map_or(0, |_| request.written),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Entry {
    /// Days since 1970, in local time.
    day: i64,
    preset: String,
    sum: Sum,
}

/// The sums of a time.
pub struct Period {
    pub all: Sum,
    /// The most used first.
    pub presets: Vec<(String, Sum)>,
    /// By number, the newest first.
    pub days: Vec<(i64, Sum)>,
}

#[derive(Debug, Default)]
pub struct Usage {
    entries: Vec<Entry>,
    changed: bool,
}

fn path() -> PathBuf {
    files::local().join("ModelLauncher").join("usage.json")
}

impl Usage {
    /// Without the file, or with a damaged one, it starts from nothing.
    pub fn load() -> Self {
        let entries = fs::read_to_string(path())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        Self {
            entries: entries.unwrap_or_default(),
            changed: false,
        }
    }

    /// Write it if there is something new.
    pub fn save(&mut self) {
        if self.changed
            && let Ok(text) = serde_json::to_string(&self.entries)
        {
            self.changed = files::write_atomic(&path(), &text).is_err();
        }
    }

    pub fn add(&mut self, day: i64, preset: &str, request: Request) {
        self.changed = true;
        self.entries.retain(|entry| entry.day > day - KEPT_DAYS);
        let same = |entry: &&mut Entry| entry.day == day && entry.preset == preset;
        match self.entries.iter_mut().find(same) {
            Some(entry) => entry.sum.add(&request.into()),
            None => self.entries.push(Entry {
                day,
                preset: preset.into(),
                sum: request.into(),
            }),
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.changed = true;
    }

    /// Since the day `from`.
    pub fn since(&self, from: i64) -> Period {
        let mut all = Sum::default();
        let mut presets: BTreeMap<&str, Sum> = BTreeMap::new();
        let mut days: BTreeMap<i64, Sum> = BTreeMap::new();
        for entry in self.entries.iter().filter(|entry| entry.day >= from) {
            all.add(&entry.sum);
            presets.entry(&entry.preset).or_default().add(&entry.sum);
            days.entry(entry.day).or_default().add(&entry.sum);
        }
        let mut presets: Vec<_> = presets
            .into_iter()
            .map(|(name, sum)| (name.to_string(), sum))
            .collect();
        presets.sort_by_key(|(_, sum)| std::cmp::Reverse(sum.written));
        Period {
            all,
            presets,
            days: days.into_iter().rev().collect(),
        }
    }
}

/// Today's number, in local time.
pub fn today() -> i64 {
    let (year, month, day) = system::local_date();
    day_number(year, month, day)
}

/// Days since 1970, by counting years from March so that leap days come last.
fn day_number(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let (era, of_era) = (year.div_euclid(400), year.rem_euclid(400));
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// The date of a day's number, as "2026-12-22".
pub fn date(day: i64) -> String {
    let day = day + 719_468;
    let (era, of_era) = (day.div_euclid(146_097), day.rem_euclid(146_097));
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let shifted = (5 * of_year + 2) / 153;
    let (day, month) = (
        of_year - (153 * shifted + 2) / 5 + 1,
        (shifted + 2) % 12 + 1,
    );
    let year = year + era * 400 + i64::from(month <= 2);
    format!("{year}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn done_lines_of_all_engines_are_read() {
        let basalt = "[server] s1 done  pp=8843/120c 0.4s 24591t/s  tg=600 582.3t/s acc=64% dl=3.3  ttft=0.4s  end=length";
        let expected = Request {
            prompt: 8843,
            cached: 120,
            written: 600,
            speed: Some(582.3),
        };
        assert_eq!(read_line(basalt), Some(expected));
        let short = "[server] s2 done  pp=23/0c 0.0s  tg=1  ttft=0.1s  end=stop";
        assert_eq!(read_line(short).unwrap().speed, None);
        let ninfer = "2026-12-22 02:10:33.094  INFO  req#1 done | openai-chat | output limit | prompt 1,060 | output 80 | cache 32 (3.0%) | TTFT 83.1 ms | total 1.3s | prefill 830.5 tok/s | decode 65.9 tok/s";
        let expected = Request {
            prompt: 1060,
            cached: 32,
            written: 80,
            speed: Some(65.9),
        };
        assert_eq!(read_line(ninfer), Some(expected));
        assert_eq!(read_line("[server] s1 read  pp=8843 3s"), None);
        assert_eq!(read_line("setup done | prompt 1 | output 2"), None);
    }

    #[test]
    fn sums_are_kept_by_day_and_preset() {
        let request = |written, speed| Request {
            prompt: 10,
            cached: 4,
            written,
            speed,
        };
        let mut usage = Usage::default();
        usage.add(100, "A", request(100, Some(50.)));
        usage.add(100, "A", request(300, Some(300.)));
        usage.add(101, "B", request(900, None));
        let Period { all, presets, days } = usage.since(0);
        assert_eq!((all.requests, all.written, all.prompt), (3, 1300, 30));
        // 400 tokens in 3 seconds, not the mean of both speeds.
        assert_eq!(all.speed().unwrap().round(), 133.);
        assert_eq!(presets[0].0, "B");
        assert_eq!(
            days.iter().map(|(day, _)| *day).collect::<Vec<_>>(),
            [101, 100]
        );
        assert_eq!(usage.since(101).all.requests, 1);
        usage.add(100 + KEPT_DAYS, "A", request(1, None));
        assert_eq!(usage.since(0).all.requests, 2);
    }

    #[test]
    fn days_are_numbered_and_named() {
        for (year, month, day, number) in [
            (1970, 1, 1, 0),
            (2000, 2, 29, 11_016),
            (2026, 12, 22, 20_809),
            (2027, 1, 1, 20_819),
        ] {
            assert_eq!(day_number(year, month, day), number);
            assert_eq!(date(number), format!("{year}-{month:02}-{day:02}"));
        }
    }
}
