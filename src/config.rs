//! The settings file, `%LOCALAPPDATA%\ModelLauncher\config.toml`.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::{apps::App, engine::Engine, files, packs, preset::Preset};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The unpacked Basalt release.
    #[serde(alias = "engine_dir")]
    pub basalt_dir: PathBuf,
    #[serde(alias = "models_dir")]
    pub basalt_models_dir: PathBuf,
    /// The unpacked releases of ninfer and its fork, each with a `models` folder.
    pub ninfer_dir: PathBuf,
    pub ninfer_all_dir: PathBuf,
    pub port: u16,
    /// Start the selected preset when the app starts.
    pub start_server: bool,
    /// The user has been told that closing the window leaves the app running.
    pub knows_tray: bool,
    /// Apps whose settings are left alone.
    pub skipped_apps: Vec<App>,
    /// Folders models were moved to, looked in besides the engines' own.
    pub model_folders: Vec<ModelFolder>,
    /// Index of the preset shown, and the one Start runs.
    pub selected: usize,
    pub presets: Vec<Preset>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelFolder {
    pub engine: Engine,
    pub path: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            basalt_dir: r"C:\basalt".into(),
            basalt_models_dir: r"C:\basalt-models".into(),
            ninfer_dir: r"C:\ninfer".into(),
            ninfer_all_dir: r"C:\ninfer-all".into(),
            // not the engines' own 8080, which many other servers use too.
            port: 8081,
            start_server: false,
            knows_tray: false,
            skipped_apps: Vec::new(),
            model_folders: Vec::new(),
            selected: 0,
            presets: vec![Preset {
                name: "Default".into(),
                ..Preset::default()
            }],
        }
    }
}

impl Config {
    pub fn engine_dir(&self, engine: Engine) -> &Path {
        match engine {
            Engine::Basalt => &self.basalt_dir,
            Engine::Ninfer => &self.ninfer_dir,
            Engine::NinferAll => &self.ninfer_all_dir,
        }
    }

    /// The engine's own models folder, where downloads go.
    pub fn models_dir(&self, engine: Engine) -> PathBuf {
        match engine {
            Engine::Basalt => self.basalt_models_dir.clone(),
            _ => self.engine_dir(engine).join("models"),
        }
    }

    /// Every folder the engine's models are looked for in, its own first.
    pub fn model_dirs(&self, engine: Engine) -> Vec<PathBuf> {
        let moved = self.model_folders.iter().filter(|f| f.engine == engine);
        std::iter::once(self.models_dir(engine))
            .chain(moved.map(|f| f.path.clone()))
            .collect()
    }

    /// Where the model `file` is; without one, where it is expected.
    pub fn model_path(&self, engine: Engine, file: &str) -> PathBuf {
        self.model_dirs(engine)
            .into_iter()
            .map(|dir| dir.join(file))
            .find(|path| path.is_file())
            .unwrap_or_else(|| self.models_dir(engine).join(file))
    }

    /// The most exact n-gram table there is for the model `file`, if its
    /// engine takes one.
    pub fn ngram_table(&self, engine: Engine, file: &str) -> Option<PathBuf> {
        if engine != Engine::NinferAll {
            return None;
        }
        self.model_dirs(engine)
            .iter()
            .flat_map(|dir| packs::scan(engine, dir))
            .filter(|pack| packs::table_fits(&pack.file, file))
            .max_by_key(|pack| pack.bytes)
            .map(|pack| pack.path())
    }

    /// Look for the engine's models in `path` too.
    pub fn with_model_folder(mut self, engine: Engine, path: PathBuf) -> Self {
        if !self.model_dirs(engine).contains(&path) {
            self.model_folders.push(ModelFolder { engine, path });
        }
        self
    }

    /// Forget the folder `path` for `engine`; its own one stays.
    pub fn without_model_folder(mut self, engine: Engine, path: &Path) -> Self {
        self.model_folders
            .retain(|f| f.engine != engine || f.path != path);
        self
    }

    /// The selected preset. There is always one; see [`normalised`](Self::normalised).
    pub fn preset(&self) -> &Preset {
        &self.presets[self.selected]
    }

    /// At least one preset, and `selected` pointing at one.
    fn normalised(self) -> Self {
        let presets = if self.presets.is_empty() {
            vec![Preset::default()]
        } else {
            self.presets
        };
        Self {
            selected: self.selected.min(presets.len() - 1),
            presets,
            ..self
        }
    }

    pub fn with_selected(self, ix: usize) -> Self {
        Self {
            selected: ix,
            ..self
        }
        .normalised()
    }

    /// Change the selected preset.
    pub fn with_preset(mut self, f: impl FnOnce(Preset) -> Preset) -> Self {
        let ix = self.selected;
        self.presets[ix] = f(self.presets[ix].clone());
        self
    }

    /// Keep `app` up to date, or leave it alone.
    pub fn with_app(mut self, app: App, on: bool) -> Self {
        self.skipped_apps.retain(|skipped| *skipped != app);
        if !on {
            self.skipped_apps.push(app);
        }
        self
    }

    /// Add `preset` after the selected one and select it.
    pub fn with_added(mut self, preset: Preset) -> Self {
        self.selected += 1;
        self.presets.insert(self.selected, preset);
        self
    }

    /// Remove the selected preset, unless it is the last one.
    pub fn without_selected(mut self) -> Self {
        if self.presets.len() > 1 {
            self.presets.remove(self.selected);
        }
        self.normalised()
    }
}

pub struct ConfigFile {
    path: PathBuf,
    /// Why the file could not be read. It is not written over then, so a typo
    /// made by hand never costs the presets.
    problem: Option<String>,
}

impl ConfigFile {
    pub fn default_path() -> PathBuf {
        files::local().join("ModelLauncher").join("config.toml")
    }

    /// Read `path`; without a readable file, start from the defaults.
    pub fn open(path: PathBuf) -> (Self, Config) {
        let (config, problem) = match load(&path) {
            Ok(config) => (config, None),
            Err(err) => (Config::default(), Some(format!("{err:#}"))),
        };
        (Self { path, problem }, config)
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub fn save(&self, config: &Config) -> Result<()> {
        ensure!(
            self.problem.is_none(),
            "config.toml could not be read, so it is not written over"
        );
        files::write_atomic(&self.path, &toml::to_string_pretty(config)?)
    }
}

fn load(path: &Path) -> Result<Config> {
    match fs::read_to_string(path) {
        Ok(text) => toml::from_str::<Config>(&text)
            .map(Config::normalised)
            .with_context(|| format!("read {}", path.display())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(err) => Err(err).with_context(|| format!("read {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("sub").join("config.toml")
    }

    #[test]
    fn settings_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let (file, config) = ConfigFile::open(at(&dir));
        assert_eq!(config, Config::default());
        let config = config
            .with_app(App::Zed, false)
            .with_added(Preset::default())
            .with_preset(|p| Preset {
                name: "Mine".into(),
                ram_cap_gib: 6,
                ..p
            });
        file.save(&config).unwrap();
        assert_eq!(ConfigFile::open(at(&dir)).1, config);
    }

    #[test]
    fn an_unreadable_file_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "port = \"oops").unwrap();
        let (file, config) = ConfigFile::open(path.clone());
        assert!(file.problem().is_some());
        assert!(file.save(&config).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "port = \"oops");
    }

    #[test]
    fn a_hand_edited_file_may_be_partial_or_point_nowhere() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "selected = 9\n[[presets]]\nname = \"Only\"\n").unwrap();
        let config = ConfigFile::open(path.clone()).1;
        assert_eq!(config.preset().name, "Only");
        assert_eq!(config.port, 8081);

        fs::write(&path, "presets = []").unwrap();
        assert_eq!(ConfigFile::open(path).1.presets.len(), 1);
    }

    #[test]
    fn a_file_from_before_ninfer_still_works() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let old = "engine_dir = 'E:\\basalt'\nmodels_dir = 'E:\\packs'\n[[presets]]\nmodel = \"m\"\nalias = \"\"\n";
        fs::write(&path, old).unwrap();
        let config = ConfigFile::open(path).1;
        assert_eq!(config.engine_dir(Engine::Basalt), Path::new(r"E:\basalt"));
        assert_eq!(config.models_dir(Engine::Basalt), Path::new(r"E:\packs"));
        assert_eq!(config.preset().engine, Engine::Basalt);
    }

    #[test]
    fn adding_and_removing_keeps_a_valid_selection() {
        let config = Config {
            presets: vec![Preset::default(); 3],
            ..Config::default()
        }
        .with_selected(2);
        let added = config.clone().with_added(Preset::default());
        assert_eq!((added.selected, added.presets.len()), (3, 4));
        assert_eq!(added.without_selected(), config);

        let mut one = config;
        for _ in 0..5 {
            one = one.without_selected();
        }
        assert_eq!((one.selected, one.presets.len()), (0, 1));
    }
}
