//! Choosing among the models on Hugging Face: their order, and which to show.

use std::time::{SystemTime, UNIX_EPOCH};

use super::Repo;
use crate::fit::Fit;

/// A choice from a fixed list.
pub trait Pick: Copy + PartialEq + 'static {
    const ALL: &'static [Self];
    fn label(self) -> &'static str;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Trending,
    LikesWeek,
    LikesMonth,
    Likes,
    Downloads,
    DownloadsAllTime,
    Newest,
    Updated,
}

impl Pick for Sort {
    const ALL: &'static [Self] = &[
        Self::Trending,
        Self::LikesWeek,
        Self::LikesMonth,
        Self::Likes,
        Self::Downloads,
        Self::DownloadsAllTime,
        Self::Newest,
        Self::Updated,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Trending => "Trending",
            Self::LikesWeek => "Most liked this week",
            Self::LikesMonth => "Most liked this month",
            Self::Likes => "Most liked of all time",
            Self::Downloads => "Most downloaded this month",
            Self::DownloadsAllTime => "Most downloaded of all time",
            Self::Newest => "Newest",
            Self::Updated => "Recently updated",
        }
    }
}

impl Sort {
    /// Hugging Face's name for it. It has none for all downloads, which are
    /// sorted here.
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Trending => "trendingScore",
            Self::LikesWeek => "likes7d",
            Self::LikesMonth => "likes30d",
            Self::Likes => "likes",
            Self::Downloads | Self::DownloadsAllTime => "downloads",
            Self::Newest => "createdAt",
            Self::Updated => "lastModified",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Any,
    Uncensored,
    Original,
}

impl Pick for Kind {
    const ALL: &'static [Self] = &[Self::Any, Self::Uncensored, Self::Original];

    fn label(self) -> &'static str {
        match self {
            Self::Any => "All kinds",
            Self::Uncensored => "Only abliterated",
            Self::Original => "Not abliterated",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ability {
    #[default]
    Any,
    Vision,
    Coding,
    Reasoning,
    Experts,
    /// Makes text searchable, and does not chat.
    Embeds,
}

impl Pick for Ability {
    const ALL: &'static [Self] = &[
        Self::Any,
        Self::Vision,
        Self::Coding,
        Self::Reasoning,
        Self::Experts,
        Self::Embeds,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Any => "Any ability",
            Self::Vision => "Reads images",
            Self::Coding => "Coding",
            Self::Reasoning => "Reasoning",
            Self::Experts => "Mixture of experts",
            Self::Embeds => "Makes code searchable",
        }
    }
}

impl Ability {
    fn tags(self) -> &'static [&'static str] {
        match self {
            Self::Any => &[],
            Self::Vision => &[
                "image-text-to-text",
                "vision",
                "vision-language",
                "multimodal",
            ],
            Self::Coding => &["coding", "code", "agentic-coding"],
            Self::Reasoning => &["reasoning", "thinking"],
            Self::Experts => &["moe", "mixture-of-experts"],
            Self::Embeds => &["feature-extraction", "sentence-similarity"],
        }
    }
}

/// When the repository was made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Added {
    #[default]
    Anytime,
    Week,
    Month,
}

impl Pick for Added {
    const ALL: &'static [Self] = &[Self::Anytime, Self::Week, Self::Month];

    fn label(self) -> &'static str {
        match self {
            Self::Anytime => "Added anytime",
            Self::Week => "Added this week",
            Self::Month => "Added this month",
        }
    }
}

/// What to show by how it runs on this PC.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hardware {
    #[default]
    Any,
    Works,
    Might,
}

impl Pick for Hardware {
    const ALL: &'static [Self] = &[Self::Any, Self::Works, Self::Might];

    fn label(self) -> &'static str {
        match self {
            Self::Any => "Any hardware",
            Self::Works => "Works on this PC",
            Self::Might => "Works or might work",
        }
    }
}

impl Hardware {
    /// Whether to show a model that fits like `fit`, `None` if not known yet.
    pub fn keeps(self, fit: Option<Fit>) -> bool {
        match self {
            Self::Any => true,
            Self::Works => fit == Some(Fit::Works),
            Self::Might => fit.is_some_and(|fit| fit != Fit::No),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Filter {
    pub kind: Kind,
    pub ability: Ability,
    pub added: Added,
    /// Looked at apart from the rest, as it takes the files' sizes.
    pub hardware: Hardware,
}

impl Filter {
    /// Whether to show `repo`, whose name must also hold every word of `text`.
    pub fn keeps(&self, repo: &Repo, text: &str, now: SystemTime) -> bool {
        let id = repo.id.to_lowercase();
        let kind = match self.kind {
            Kind::Any => true,
            Kind::Uncensored => repo.is_uncensored(),
            Kind::Original => !repo.is_uncensored(),
        };
        let since = match self.added {
            Added::Anytime => None,
            Added::Week => Some(date(now, 7)),
            Added::Month => Some(date(now, 30)),
        };
        kind && (self.ability == Ability::Any || repo.has_tag(self.ability.tags()))
            && since.is_none_or(|since| repo.created_at >= since)
            && text
                .to_lowercase()
                .split_whitespace()
                .all(|word| id.contains(word))
    }
}

/// The date `days` before `now`, as "2026-12-22".
fn date(now: SystemTime, days: u64) -> String {
    let seconds = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    // Howard Hinnant's civil_from_days, for dates after 1970.
    let z = (seconds / 86_400).saturating_sub(days) + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// 2026-12-22 00:00 UTC.
    fn now() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_797_897_600)
    }

    fn repo(id: &str, created: &str, tags: &[&str]) -> Repo {
        let json = serde_json::json!({"id": id, "createdAt": created, "tags": tags});
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn dates_cross_months_and_leap_days() {
        assert_eq!(date(now(), 0), "2026-12-22");
        assert_eq!(date(now(), 30), "2026-11-22");
        assert_eq!(date(now(), 356), "2025-12-31");
        let leap = UNIX_EPOCH + Duration::from_secs(1_709_251_200);
        assert_eq!(
            (date(leap, 0), date(leap, 1)),
            ("2024-03-01".into(), "2024-02-29".into())
        );
    }

    #[test]
    fn uncensored_models_are_known_by_name_or_tag_but_not_by_their_base() {
        let base = "base_model:x/Qwen-abliterated";
        let kinds = [
            repo("a/Qwen4-Heretic-V2", "", &[]),
            repo("a/Qwen4", "", &["uncensored"]),
            repo("a/Qwen4", "", &[base]),
        ];
        assert_eq!(kinds.map(|r| r.is_uncensored()), [true, true, false]);
    }

    #[test]
    fn models_for_searches_are_told_from_those_for_speech() {
        let tag = "feature-extraction";
        assert!(repo("a/bge-small-en-gguf", "", &[tag]).embeds());
        assert!(repo("a/Laya-GGUF", "", &[tag, "sentence-similarity"]).embeds());
        assert!(!repo("a/Audio8-TTS", "", &[tag]).embeds());
        assert!(!repo("a/embedded-chat", "", &[tag, "text-generation"]).embeds());
    }

    #[test]
    fn filters_go_together() {
        let filter = Filter {
            kind: Kind::Uncensored,
            ability: Ability::Vision,
            added: Added::Week,
            ..Filter::default()
        };
        let keeps = |id, created, tags: &[&str]| {
            filter.keeps(&repo(id, created, tags), "QWEN4 basalt", now())
        };
        let (new, tags) = ("2026-12-20T08:00:00.000Z", ["vision", "abliterated"]);
        assert!(keeps("a/Qwen4-35B-Basalt", new, &tags));
        assert!(!keeps("a/Qwen3.8-Basalt", new, &tags));
        assert!(!keeps("a/Qwen4-35B-Basalt", new, &["vision"]));
        assert!(!keeps("a/Qwen4-35B-Basalt", new, &["abliterated"]));
        assert!(!keeps(
            "a/Qwen4-35B-Basalt",
            "2026-12-01T08:00:00.000Z",
            &tags
        ));
        assert!(Filter::default().keeps(&repo("a/b", "", &[]), "", now()));
    }
}
