//! Where the models on this computer came from, to tell when their makers have
//! put up a newer version.

use std::{fs, path::PathBuf};

use serde::{Deserialize, Serialize};

use crate::{engine::Engine, files, packs::Pack, transfer::Wanted};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Origin {
    engine: Engine,
    /// As it was downloaded; `file` is its name here.
    pub wanted: Wanted,
}

#[derive(Debug, Default, PartialEq)]
pub struct Origins(Vec<Origin>);

fn path() -> PathBuf {
    files::local().join("ModelLauncher").join("origins.json")
}

impl Origins {
    /// Without the file, or with a damaged one, only the notices are missing.
    pub fn load() -> Self {
        let known = fs::read_to_string(path())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        Self(known.unwrap_or_default())
    }

    pub fn save(&self) {
        if let Ok(text) = serde_json::to_string_pretty(&self.0) {
            let _ = files::write_atomic(&path(), &text);
        }
    }

    pub fn insert(&mut self, engine: Engine, wanted: Wanted) {
        self.0
            .retain(|o| o.engine != engine || !o.wanted.file.eq_ignore_ascii_case(&wanted.file));
        self.0.push(Origin { engine, wanted });
    }

    /// Of a file that is still the one that was downloaded.
    pub fn of(&self, pack: &Pack) -> Option<&Origin> {
        self.0.iter().find(|o| {
            o.engine == pack.engine
                && o.wanted.size() == pack.bytes
                && o.wanted.file.eq_ignore_ascii_case(&pack.file)
        })
    }

    /// Learn it for files that came another way, or before this was kept: one
    /// of the same name and size on Hugging Face. Whether any was new.
    pub fn learn(&mut self, engine: Engine, packs: &[Pack], listed: &[Wanted]) -> bool {
        let mut learned = false;
        for pack in packs.iter().filter(|pack| pack.engine == engine) {
            if self.of(pack).is_some() {
                continue;
            }
            let same = listed
                .iter()
                .flat_map(|wanted| [wanted.clone(), wanted.with_owner()])
                .find(|w| w.size() == pack.bytes && w.file.eq_ignore_ascii_case(&pack.file));
            if let Some(wanted) = same {
                self.insert(engine, wanted);
                learned = true;
            }
        }
        learned
    }
}

impl Origin {
    /// The file that has taken its place in its repository, if one has.
    pub fn newer<'a>(&self, listed: &'a [Wanted]) -> Option<&'a Wanted> {
        listed
            .iter()
            .find(|w| w.path == self.wanted.path && !w.is_same_version(&self.wanted))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(repo: &str, sha256: &str, bytes: u64) -> Wanted {
        Wanted {
            repo: repo.into(),
            path: "m.basalt".into(),
            file: "m.basalt".into(),
            bytes,
            sha256: sha256.into(),
            replaces: false,
            later: Vec::new(),
        }
    }

    fn pack(file: &str, bytes: u64) -> Pack {
        Pack {
            engine: Engine::Basalt,
            file: file.into(),
            dir: PathBuf::new(),
            bytes,
            is_adapter: false,
        }
    }

    #[test]
    fn a_changed_file_in_the_repository_is_newer() {
        let mut origins = Origins::default();
        origins.insert(Engine::Basalt, wanted("a/r", "one", 5));
        let origin = origins.of(&pack("M.basalt", 5)).unwrap().clone();
        assert_eq!(origin.newer(&[wanted("a/r", "one", 5)]), None);
        let next = [wanted("a/r", "two", 6)];
        assert_eq!(origin.newer(&next), Some(&next[0]));
        assert_eq!(origin.newer(&[]), None);
        // Replaced by hand, so nothing is known of it.
        assert_eq!(origins.of(&pack("m.basalt", 6)), None);
    }

    #[test]
    fn files_from_before_are_recognised_by_name_and_size() {
        let mut origins = Origins::default();
        let packs = [pack("b-m.basalt", 7), pack("m.basalt", 9)];
        let listed = [wanted("a/r", "one", 5), wanted("b/r", "two", 7)];
        assert!(origins.learn(Engine::Basalt, &packs, &listed));
        assert_eq!(origins.of(&packs[0]).unwrap().wanted.repo, "b/r");
        assert_eq!(origins.of(&packs[1]), None);
        assert!(!origins.learn(Engine::Basalt, &packs, &listed));
    }
}
