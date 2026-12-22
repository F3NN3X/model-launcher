//! Finding the fastest settings of a preset by trying them on this PC, one start
//! after the other. A few are enough: first the drafters, then the KV caches with
//! the best of those, and at last a longer and a shorter context.

use std::time::Duration;

use crate::{
    bench::Speed,
    preset::{Choice as _, ContextSize, Drafter, Kv, Preset},
};

/// Speeds this close are the same: the same settings differed by up to 11%
/// between starts.
const CLOSE: f64 = 1.12;

/// The settings there are to choose from.
#[derive(Clone, Debug, Default)]
pub struct Choices {
    pub drafters: Vec<Drafter>,
    pub kvs: Vec<Kv>,
    /// From short to long, and none that is too short to test.
    pub contexts: Vec<ContextSize>,
}

/// What came of one of them.
#[derive(Clone, Debug)]
pub struct Try {
    pub preset: Preset,
    /// Or why it did not work.
    pub speed: Result<Speed, String>,
}

impl Try {
    /// How long a usual step of a coding tool takes: it reads a file or two and
    /// writes a page.
    fn time(&self) -> Option<Duration> {
        const READ: f64 = 8_000.;
        const WRITTEN: f64 = 600.;
        let speed = self.speed.as_ref().ok()?;
        let seconds = READ / f64::from(speed.read) + WRITTEN / f64::from(speed.write);
        Duration::try_from_secs_f64(seconds).ok()
    }
}

/// What a preset has of the settings that are tried.
fn settings(preset: &Preset) -> (Drafter, Kv, ContextSize) {
    (
        preset.effective_drafter(),
        preset.effective_kv(),
        preset.context,
    )
}

/// In a few words, such as "MTP · nvfp4 · 131,072".
pub fn name(preset: &Preset) -> String {
    let (drafter, kv, context) = settings(preset);
    let drafter = match drafter {
        Drafter::Off => "No drafting",
        drafter => drafter.label(),
    };
    [drafter, kv.label(), context.label()].join(" · ")
}

/// The fastest one. Of those that are about as fast it is the one with the
/// longest context, and then the one tried first, which changes the least.
pub fn best(tries: &[Try]) -> Option<&Try> {
    let timed = || tries.iter().filter_map(|one| Some((one, one.time()?)));
    let fastest = timed().map(|(_, time)| time).min()?;
    timed()
        .filter(|(_, time)| time.as_secs_f64() <= fastest.as_secs_f64() * CLOSE)
        .map(|(one, _)| one)
        // Of equal ones `max_by_key` takes the last.
        .rev()
        .max_by_key(|one| one.preset.context)
}

/// What to try after `tries` for the preset `base`; `None` once it is enough.
pub fn next(base: &Preset, tries: &[Try], choices: &Choices) -> Option<Preset> {
    let is_new = |preset: &Preset| {
        let tried = |one: &Try| settings(&one.preset) == settings(preset);
        !tries.iter().any(tried)
    };
    if tries.is_empty() {
        return Some(base.clone());
    }
    // Only among those that differ in what was tried until then.
    let best_where = |is: &dyn Fn(&Preset) -> bool| {
        let alike: Vec<Try> = tries
            .iter()
            .filter(|one| is(&one.preset))
            .cloned()
            .collect();
        best(&alike).map_or(base.clone(), |one| one.preset.clone())
    };
    let is_context = |preset: &Preset| preset.context == base.context;

    let drafters = choices.drafters.iter().map(|drafter| Preset {
        drafter: *drafter,
        ..base.clone()
    });
    if let Some(preset) = drafters.into_iter().find(is_new) {
        return Some(preset);
    }
    let drafted = best_where(&|preset| is_context(preset) && preset.kv == base.kv);
    let kvs = choices.kvs.iter().map(|kv| Preset {
        kv: *kv,
        ..drafted.clone()
    });
    if let Some(preset) = kvs.into_iter().find(is_new) {
        return Some(preset);
    }
    let cached = best_where(&is_context);
    let longer = choices.contexts.iter().find(|size| **size > base.context);
    let shorter = choices.contexts.iter().rfind(|size| **size < base.context);
    let contexts = longer.into_iter().chain(shorter).map(|context| Preset {
        context: *context,
        ..cached.clone()
    });
    contexts.into_iter().find(is_new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Engine;

    fn base() -> Preset {
        Preset {
            context: ContextSize(32_768),
            ..Preset::default().with_model(Engine::LlamaCpp, "m.gguf".into())
        }
    }

    fn speed(read: f32, write: f32) -> Speed {
        Speed {
            read,
            write,
            vram_gib: None,
            settings: String::new(),
        }
    }

    /// All that is tried, where `run` gives the speed of each.
    fn all(run: impl Fn(&Preset) -> Result<Speed, String>) -> Vec<Try> {
        let choices = Choices {
            drafters: vec![Drafter::File, Drafter::Off, Drafter::Mtp],
            kvs: vec![Kv::Q8, Kv::F16, Kv::Q4],
            contexts: [16_384, 32_768, 65_536].map(ContextSize).into(),
        };
        let mut tries = Vec::new();
        while let Some(preset) = next(&base(), &tries, &choices) {
            tries.push(Try {
                speed: run(&preset),
                preset,
            });
            assert!(tries.len() < 20, "it goes on for ever");
        }
        tries
    }

    #[test]
    fn each_setting_is_tried_with_the_best_of_those_before() {
        let tries = all(|preset| {
            let drafted = if preset.drafter == Drafter::Mtp {
                2.
            } else {
                1.
            };
            let cached = if preset.kv == Kv::F16 { 1.5 } else { 1. };
            Ok(speed(4_000., 100. * drafted * cached))
        });
        assert_eq!(name(&tries[0].preset), "No drafting · q8_0 · 32,768");
        // The start, two more drafters, two more caches and two contexts.
        assert_eq!(tries.len(), 7);
        assert!(
            tries[3..]
                .iter()
                .all(|one| one.preset.drafter == Drafter::Mtp)
        );
        assert!(tries[5..].iter().all(|one| one.preset.kv == Kv::F16));
        // As fast with a longer context, which is worth having.
        let best = best(&tries).unwrap();
        assert_eq!(name(&best.preset), "MTP · f16 · 65,536");
    }

    #[test]
    fn what_does_not_start_is_passed_over_and_noise_changes_nothing() {
        let tries = all(|preset| match preset.context.0 {
            65_536 => Err("out of memory".into()),
            _ if preset.drafter == Drafter::File => Err("no".into()),
            _ if preset.kv == Kv::Q4 => Ok(speed(4_000., 103.)),
            _ => Ok(speed(4_000., 100.)),
        });
        assert_eq!(best(&tries).unwrap().preset, base());
        assert!(best(&all(|_| Err("no".into()))).is_none());
    }

    #[test]
    fn a_short_context_only_wins_if_it_is_clearly_faster() {
        let with = |short: f32| {
            let tries = all(|preset| {
                let is_short = preset.context.0 == 16_384;
                Ok(speed(4_000., if is_short { short } else { 50. }))
            });
            best(&tries).unwrap().preset.context.0
        };
        assert_eq!((with(51.), with(90.)), (65_536, 16_384));
    }
}
