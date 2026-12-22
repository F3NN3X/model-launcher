//! Whether a model can run on this PC, judged from its size and name.

use crate::{engine::Engine, jobs::gib, packs};

const GIB: u64 = 1 << 30;
/// Video memory for Windows, the engine and a context of a useful length.
const ROOM: u64 = 4 * GIB;
/// The least a model starts with.
const TIGHT: u64 = 2 * GIB;
/// RAM left to Windows and other apps when experts are kept in it.
const RAM_SPARE: u64 = 12 * GIB;

/// Parts of names of models that are mixtures of experts, besides those with
/// a count of active parameters, such as A3B.
const EXPERTS: [&str; 9] = [
    "deepseek",
    "flash-next",
    "glm-5",
    "hy4-flash",
    "ernie-5",
    "inkling",
    "mistral-5-nano",
    "nemochonk",
    "edge0",
];

/// The n-gram tables inside Basalt's and ninfer's model files. They are read
/// from the SSD or RAM, so they do not count for the card.
const TABLES: [(&str, u64); 3] = [
    ("qwen4-35b-a3b", 11_520_262_144),
    ("deepseek-v4.1-flash", 110_940_717_600),
    ("hy4-flash", 59 * GIB),
];

/// What counts of this PC.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pc {
    /// CUDA compute capability of the first card, such as (12, 0).
    pub compute: (i32, i32),
    pub vram: u64,
    pub ram: u64,
}

/// From worst to best.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fit {
    No,
    Maybe,
    Works,
}

impl Fit {
    pub fn label(self) -> &'static str {
        match self {
            Self::No => "Does not work",
            Self::Maybe => "Might work",
            Self::Works => "Works",
        }
    }
}

/// Judge the model file `file` of the repository `repo`; `None` for n-gram
/// tables. The reason is a short sentence.
pub fn judge(
    engine: Engine,
    repo: &str,
    file: &str,
    bytes: u64,
    pc: Option<Pc>,
) -> Option<(Fit, String)> {
    if packs::is_table(file) {
        return None;
    }
    let Some(pc) = pc else {
        return Some((Fit::No, "No NVIDIA card was found".into()));
    };
    let name = format!("{repo}/{file}").to_lowercase().replace('_', "-");
    if let Err(why) = card_suits(engine, pc) {
        return Some((Fit::No, why.into()));
    }

    let weights = bytes.saturating_sub(table_inside(engine, &name, bytes));
    let experts = has_experts(&name);
    // Of Basalt's mixtures only this one must be on the card as a whole.
    let can_use_ram = experts
        && match engine {
            Engine::Basalt => !name.contains("qwen3.6-35b-a3b"),
            Engine::Ninfer => false,
            Engine::NinferAll => true,
        };
    let doubt = made_for_another(engine, &name, pc);
    let with_ram = pc.vram + pc.ram.saturating_sub(RAM_SPARE);
    let verdict = if weights + ROOM <= pc.vram {
        match doubt {
            Some(why) => (Fit::Maybe, why.into()),
            None => (Fit::Works, "Fits on the card".into()),
        }
    } else if can_use_ram && weights + ROOM <= with_ram {
        let how = match engine {
            Engine::NinferAll => {
                "Too large for the card: add --expert-residency host to the preset's options to keep part in RAM, which is slower"
            }
            _ => "Too large for the card, so part of it runs from RAM, which is slower",
        };
        (Fit::Maybe, how.into())
    } else if weights + TIGHT <= pc.vram {
        let why = "Fills the card, so there is room for a short context at most";
        (Fit::Maybe, why.into())
    } else if can_use_ram {
        let why = format!(
            "Needs about {}, more than the card and RAM have to spare",
            gib(weights + ROOM)
        );
        (Fit::No, why)
    } else {
        let why = format!(
            "Needs about {} of video memory; the card has {}",
            gib(weights + ROOM),
            gib(pc.vram)
        );
        (Fit::No, why)
    };
    Some(verdict)
}

/// Whether the engine runs on the card at all, by its own requirements.
fn card_suits(engine: Engine, pc: Pc) -> Result<(), &'static str> {
    match engine {
        Engine::Basalt if pc.compute.0 != 12 => Err("Basalt needs an RTX 50 card"),
        Engine::Ninfer if pc.compute != (12, 0) || pc.vram < 30 * GIB => {
            Err("ninfer needs an RTX 5090")
        }
        Engine::NinferAll if pc.compute.0 < 6 => Err("NInfer-all needs a GTX 10 card or newer"),
        _ => Ok(()),
    }
}

/// Why a model that has the right size may still not run.
fn made_for_another(engine: Engine, name: &str, pc: Pc) -> Option<&'static str> {
    if engine == Engine::Ninfer && ["3090", "4090"].iter().any(|card| name.contains(card)) {
        return Some("Made for another card's version of ninfer");
    }
    let is_blackwell_format = ["nvfp4", "mxfp"].iter().any(|format| name.contains(format));
    (is_blackwell_format && pc.compute.0 < 12).then_some("Its number format is made for RTX 50")
}

fn table_inside(engine: Engine, name: &str, bytes: u64) -> u64 {
    // NInfer-all has them in files of their own.
    if engine == Engine::NinferAll {
        return 0;
    }
    TABLES
        .iter()
        .find(|(model, table)| name.contains(model) && *table < bytes)
        .map_or(0, |(_, table)| *table)
}

fn has_experts(name: &str) -> bool {
    let active = name.split(['-', '/', '.']).any(|part| {
        part.strip_prefix('a')
            .and_then(|part| part.strip_suffix('b'))
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    });
    active || EXPERTS.iter().any(|model| name.contains(model))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RTX_5090: Pc = Pc {
        compute: (12, 0),
        vram: 32_607 << 20,
        ram: 65_206 << 20,
    };

    fn fit(engine: Engine, name: &str, gib: f64, pc: Pc) -> Fit {
        let bytes = (gib * GIB as f64) as u64;
        judge(engine, "o/r", name, bytes, Some(pc)).unwrap().0
    }

    /// Each of these ran, or is over the documented limit.
    #[test]
    fn models_on_an_rtx_5090() {
        let on = |engine, name, gib| fit(engine, name, gib, RTX_5090);
        use Engine::{Basalt, Ninfer, NinferAll};
        assert_eq!(on(Basalt, "Qwen4-35B-A3B-NVFP4.basalt", 32.), Fit::Works);
        assert_eq!(on(Basalt, "Qwen4-35B-A3B-MXFP8.basalt", 57.6), Fit::Maybe);
        assert_eq!(on(Basalt, "Gemma-4-31B-FP8.basalt", 31.), Fit::No);
        assert_eq!(on(Basalt, "Qwen3.6-35B-A3B-FP8.basalt", 36.), Fit::No);
        assert_eq!(on(Ninfer, "qwen3_8_27b_nvfp4.ninfer", 22.1), Fit::Works);
        assert_eq!(on(Ninfer, "qwen4_35b_a3b.ninfer", 31.9), Fit::Works);
        assert_eq!(on(Ninfer, "big_27b.ninfer", 29.), Fit::Maybe);
        assert_eq!(on(Ninfer, "big_27b.ninfer", 31.), Fit::No);
        assert_eq!(
            on(NinferAll, "NemoChonk-95B-A7B-v4.ninfer", 56.9),
            Fit::Maybe
        );
        assert_eq!(on(NinferAll, "DeepSeek-V4.1-Flash.ninfer", 120.), Fit::No);
    }

    #[test]
    fn other_cards() {
        let rtx_4090 = Pc {
            compute: (8, 9),
            vram: 24 * GIB,
            ..RTX_5090
        };
        assert_eq!(fit(Engine::Basalt, "a.basalt", 1., rtx_4090), Fit::No);
        assert_eq!(fit(Engine::Ninfer, "a.ninfer", 1., rtx_4090), Fit::No);
        assert_eq!(
            fit(Engine::NinferAll, "a-IQ4.ninfer", 9., rtx_4090),
            Fit::Works
        );
        assert_eq!(
            fit(Engine::NinferAll, "a-NVFP4.ninfer", 9., rtx_4090),
            Fit::Maybe
        );
        assert_eq!(
            judge(Engine::NinferAll, "o/r", "a.ninfer", 1, None)
                .unwrap()
                .0,
            Fit::No
        );
    }

    #[test]
    fn a_table_is_not_judged() {
        let table = "Qwen4-35B-A3B-ngram-table-BF16.ninfer";
        assert_eq!(
            judge(Engine::NinferAll, "o/r", table, 1, Some(RTX_5090)),
            None
        );
    }

    #[test]
    fn mixtures_of_experts_are_known_by_name() {
        let is = |name: &str| has_experts(name);
        assert!(is("o/qwen4-35b-a3b.basalt") && is("o/deepseek-v4.1-flash"));
        assert!(!is("o/qwen3.8-27b-abliterated") && !is("o/ab-27b"));
    }
}
