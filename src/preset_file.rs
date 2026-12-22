//! Presets in a file of their own, to keep or to give to someone else.

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::{config::Config, preset::Preset};

/// More are a mistake, and would fill the window.
const MOST: usize = 200;

#[derive(Serialize, Deserialize)]
struct File {
    presets: Vec<Preset>,
}

/// Without what the tests found, which only says something about this computer.
pub fn write(presets: &[Preset]) -> Result<String> {
    let presets = presets.iter().map(without_speed).collect();
    Ok(toml::to_string_pretty(&File { presets })?)
}

pub fn read(text: &str) -> Result<Vec<Preset>> {
    let file: File = toml::from_str(text).context("The file has no presets of this app")?;
    ensure!(!file.presets.is_empty(), "The file has no presets");
    ensure!(
        file.presets.len() <= MOST,
        "The file has more than {MOST} presets"
    );
    for preset in &file.presets {
        ensure!(
            (1..=64).contains(&preset.parallel) && preset.ram_cap_gib <= 1024,
            "“{}” has a setting that is out of range",
            preset.name
        );
    }
    // The template is in a file of the other computer.
    let local = |preset| Preset {
        template: None,
        ..without_speed(preset)
    };
    Ok(file.presets.iter().map(local).collect())
}

fn without_speed(preset: &Preset) -> Preset {
    Preset {
        speed: None,
        skills: None,
        ..preset.clone()
    }
}

/// Add those of `presets` that are not there yet, each under a name of its own,
/// and return the ones added.
pub fn add(mut config: Config, presets: Vec<Preset>) -> (Config, Vec<Preset>) {
    let mut added = Vec::new();
    for preset in presets {
        if config.presets.iter().any(|p| without_speed(p) == preset) {
            continue;
        }
        let is_taken = |name: &str| config.presets.iter().any(|p| p.name == name);
        let name = if is_taken(&preset.name) {
            (2..)
                .map(|n| format!("{} {n}", preset.name))
                .find(|name| !is_taken(name))
                .unwrap_or_default()
        } else {
            preset.name.clone()
        };
        let preset = Preset { name, ..preset };
        config.presets.push(preset.clone());
        added.push(preset);
    }
    (config, added)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bench::Speed;

    fn preset(name: &str, parallel: u32) -> Preset {
        Preset {
            name: name.into(),
            parallel,
            speed: Some(Speed {
                read: 1.,
                write: 2.,
                vram_gib: None,
                settings: "x".into(),
            }),
            ..Preset::default()
        }
    }

    #[test]
    fn presets_come_back_once_and_under_their_own_names() {
        let config = Config {
            presets: vec![preset("A", 1), preset("B", 2)],
            ..Config::default()
        };
        let text = write(&config.presets).unwrap();
        assert!(!text.contains("speed"));
        let (same, added) = add(config.clone(), read(&text).unwrap());
        assert_eq!((same, added.len()), (config.clone(), 0));

        let theirs = write(&[preset("A", 9), preset("A", 8)]).unwrap();
        let (more, _) = add(config, read(&theirs).unwrap());
        let names: Vec<_> = more.presets.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["A", "B", "A 2", "A 3"]);
    }

    #[test]
    fn other_files_are_refused() {
        assert!(read("port = 1").is_err());
        assert!(read("presets = []").is_err());
        assert!(read(&write(&[preset("A", 65)]).unwrap()).is_err());
    }
}
