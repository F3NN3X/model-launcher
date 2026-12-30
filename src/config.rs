//! The settings file, `%LOCALAPPDATA%\ModelLauncher\config.toml`.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::{
    apps::App,
    bench::Speed,
    engine::Engine,
    engines,
    family::{self, Traits},
    files, packs,
    preset::{IdleUnload, Preset},
    trial::Skills,
};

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
    pub llama_dir: PathBuf,
    pub relic_dir: PathBuf,
    pub strata_dir: PathBuf,
    /// The versions in use of the engines that the app installed. For the others
    /// the user's own copies above are used.
    pub managed: Vec<Managed>,
    /// One folder for all models, with a subfolder for each engine. Without it
    /// each engine has its own.
    pub models_folder: Option<PathBuf>,
    pub port: u16,
    /// The name that every model is served as, so that apps need one entry.
    #[serde(default = "first_model_id")]
    pub model_id: String,
    /// Let other devices in the network use the model.
    pub share: bool,
    /// The folder Claude Code was last opened in.
    pub claude_folder: Option<PathBuf>,
    /// Start the server when an app asks for the model.
    pub on_demand: bool,
    /// How long nobody asks for anything before it is stopped then.
    pub idle_stop_secs: IdleUnload,
    /// Keep the PC from going to sleep while a model answers.
    pub keep_awake: bool,
    /// The preset that ran last, by name.
    pub last_run: Option<String>,
    pub theme: Theme,
    pub downloads_at_once: AtOnce,
    /// Megabytes per second for all downloads together; 0 for no limit.
    pub download_limit: u32,
    /// The user has been through the guide, or did not want it.
    pub knows_guide: bool,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    System,
    Dark,
    Light,
}

/// How many downloads go at the same time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AtOnce(pub usize);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelFolder {
    pub engine: Engine,
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Managed {
    pub engine: Engine,
    pub version: String,
}

/// The only name there was before it could be changed, which the apps and
/// scripts of those who have a settings file still use.
fn first_model_id() -> String {
    "qwen-local".into()
}

/// Whether every engine and app takes `text` as a model's name.
pub fn is_model_id(text: &str) -> bool {
    (1..=64).contains(&text.len())
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-:/".contains(c))
}

impl Default for Config {
    fn default() -> Self {
        Self {
            basalt_dir: r"C:\basalt".into(),
            basalt_models_dir: r"C:\basalt-models".into(),
            ninfer_dir: r"C:\ninfer".into(),
            ninfer_all_dir: r"C:\ninfer-all".into(),
            llama_dir: r"C:\llama.cpp".into(),
            relic_dir: r"C:\strata-relic".into(),
            strata_dir: r"C:\strata".into(),
            managed: Vec::new(),
            models_folder: None,
            // not the engines' own 8080, which many other servers use too.
            port: 8081,
            model_id: "local-model".into(),
            share: false,
            claude_folder: None,
            on_demand: false,
            idle_stop_secs: IdleUnload(900),
            keep_awake: true,
            last_run: None,
            theme: Theme::System,
            downloads_at_once: AtOnce(2),
            download_limit: 0,
            knows_guide: false,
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
    /// The engine in use: the app's version of it, or else the user's copy.
    pub fn engine_dir(&self, engine: Engine) -> PathBuf {
        match self.managed_version(engine) {
            Some(version) => engines::dir(engine, version),
            None => self.own_engine_dir(engine).into(),
        }
    }

    pub fn managed_version(&self, engine: Engine) -> Option<&str> {
        let managed = self.managed.iter().find(|m| m.engine == engine)?;
        Some(&managed.version)
    }

    /// Use the app's `version` of the engine, or the user's copy without one.
    pub fn with_managed(mut self, engine: Engine, version: Option<String>) -> Self {
        self.managed.retain(|m| m.engine != engine);
        let managed = version.map(|version| Managed { engine, version });
        self.managed.extend(managed);
        self
    }

    pub fn own_engine_dir(&self, engine: Engine) -> &Path {
        match engine {
            Engine::Basalt => &self.basalt_dir,
            Engine::Ninfer => &self.ninfer_dir,
            Engine::NinferAll => &self.ninfer_all_dir,
            Engine::LlamaCpp => &self.llama_dir,
            Engine::Relic => &self.relic_dir,
            Engine::Strata => &self.strata_dir,
            Engine::Other => Path::new(""),
        }
    }

    /// The engine's own models folder, where downloads go.
    pub fn models_dir(&self, engine: Engine) -> PathBuf {
        match (&self.models_folder, engine) {
            (Some(all), _) => all.join(engine.folder()),
            (None, Engine::Basalt) => self.basalt_models_dir.clone(),
            _ => self.own_engine_dir(engine).join("models"),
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

    /// What the preset's model says about itself; ninfer's do not.
    pub fn traits(&self, preset: &Preset) -> Option<Traits> {
        // strata-relic runs one kind, and Strata knows by itself.
        let is_silent = preset.engine.is_ninfer()
            || matches!(
                preset.engine,
                Engine::Relic | Engine::Strata | Engine::Other
            );
        if is_silent || preset.model.is_empty() {
            return None;
        }
        let traits = family::traits(&self.model_path(preset.engine, &preset.model))?;
        Some(match preset.engine {
            // Its image reader is in a file of its own.
            Engine::LlamaCpp => {
                let (engine, model) = (preset.engine, &preset.model);
                traits
                    .with_vision(self.companion(engine, model).is_some())
                    .with_draft(self.draft_model(engine, model).is_some())
            }
            _ => traits,
        })
    }

    /// The file that goes with the model `file`, the most exact if there are
    /// several: its n-gram table for NInfer-all and strata-relic, its image reader for llama.cpp.
    pub fn companion(&self, engine: Engine, file: &str) -> Option<PathBuf> {
        self.helper(engine, file, |helper| !packs::is_draft(helper))
    }

    /// The file with a small model that guesses ahead for llama.cpp's or
    /// strata-relic's `file`.
    pub fn draft_model(&self, engine: Engine, file: &str) -> Option<PathBuf> {
        self.helper(engine, file, packs::is_draft)
    }

    fn helper(&self, engine: Engine, file: &str, is: fn(&str) -> bool) -> Option<PathBuf> {
        if !matches!(engine, Engine::NinferAll | Engine::LlamaCpp | Engine::Relic) {
            return None;
        }
        self.model_dirs(engine)
            .iter()
            .flat_map(|dir| packs::scan(engine, dir))
            .filter(|pack| is(&pack.file) && packs::table_fits(&pack.file, file))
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

    /// Keep all models in one folder, or each engine's in its own again. The
    /// folders used until now are still looked in while they have models.
    pub fn with_models_folder(self, all: Option<PathBuf>) -> Self {
        let before = Engine::ALL.map(|engine| (engine, self.models_dir(engine)));
        let mut config = Self {
            models_folder: all,
            ..self
        };
        for (engine, dir) in before {
            if packs::in_use(engine, &dir) {
                config = config.with_model_folder(engine, dir);
            }
        }
        for engine in Engine::ALL {
            let own = config.models_dir(engine);
            config = config.without_model_folder(engine, &own);
        }
        config
    }

    /// Forget the folder `path` for `engine`; its own one stays.
    pub fn without_model_folder(mut self, engine: Engine, path: &Path) -> Self {
        self.model_folders
            .retain(|f| f.engine != engine || f.path != path);
        self
    }

    /// The name that `preset` is served as.
    pub fn id_of<'a>(&'a self, preset: &'a Preset) -> &'a str {
        match preset.own_id.trim() {
            "" => &self.model_id,
            own => own,
        }
    }

    /// Whether `preset` has the name that one at a time is served as.
    pub fn is_shared(&self, preset: &Preset) -> bool {
        self.id_of(preset) == self.model_id
    }

    /// The preset behind the shared name while none runs: on request the one that
    /// ran last, and otherwise the one that Start would run.
    pub fn main_preset(&self) -> &Preset {
        let shared = |preset: &&Preset| self.is_shared(preset);
        let named = |preset: &&Preset| Some(&preset.name) == self.last_run.as_ref();
        let last = self.presets.iter().filter(shared).find(named);
        let selected = Some(self.preset()).filter(shared);
        let known = match self.on_demand {
            true => last.or(selected),
            false => selected.or(last),
        };
        known
            .or_else(|| self.presets.iter().find(shared))
            .unwrap_or(self.preset())
    }

    /// The presets that are served beside it, the first of each name.
    pub fn beside(&self) -> Vec<&Preset> {
        let mut found: Vec<&Preset> = Vec::new();
        for preset in self.presets.iter().filter(|preset| !self.is_shared(preset)) {
            let id = self.id_of(preset);
            if is_model_id(id) && found.iter().all(|other| self.id_of(other) != id) {
                found.push(preset);
            }
        }
        found
    }

    /// The preset that is served as `id`.
    pub fn preset_for(&self, id: &str) -> Option<&Preset> {
        let main = self.main_preset();
        if id == self.id_of(main) {
            return Some(main);
        }
        let mut beside = self.beside().into_iter();
        beside.find(|preset| self.id_of(preset) == id)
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
            downloads_at_once: AtOnce(self.downloads_at_once.0.clamp(1, 8)),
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

    /// Keep what a test of the preset `name` found, unless its settings have been
    /// changed since.
    pub fn with_speed(mut self, name: &str, speed: Speed) -> Self {
        let tested = self
            .presets
            .iter_mut()
            .find(|p| p.name == name && p.settings_id() == speed.settings);
        if let Some(preset) = tested {
            preset.speed = Some(speed);
        }
        self
    }

    /// The same for what a test for coding found.
    pub fn with_skills(mut self, name: &str, skills: Skills) -> Self {
        let tested = self
            .presets
            .iter_mut()
            .find(|p| p.name == name && p.settings_id() == skills.settings);
        if let Some(preset) = tested {
            preset.skills = Some(skills);
        }
        self
    }

    /// `preset` with a model id of its own if its model does not chat: it would
    /// take the place of one that does, under the name that apps chat with.
    pub fn with_own_id(&self, preset: Preset) -> Preset {
        const USUAL: &str = "local-embed";
        let embeds = self.traits(&preset).is_some_and(|traits| traits.embeds());
        if !embeds {
            // It was only for the model before.
            let was_given = preset.own_id == USUAL
                || preset
                    .own_id
                    .strip_prefix(USUAL)
                    .and_then(|rest| rest.strip_prefix('-'))
                    .is_some_and(|n| n.parse::<u32>().is_ok());
            let own_id = if was_given {
                String::new()
            } else {
                preset.own_id
            };
            return Preset { own_id, ..preset };
        }
        if !preset.own_id.trim().is_empty() {
            return preset;
        }
        let is_free = |id: &String| {
            *id != self.model_id && self.presets.iter().all(|other| self.id_of(other) != id)
        };
        let more = (2..).map(|n| format!("{USUAL}-{n}"));
        let own_id = std::iter::once(USUAL.to_string()).chain(more).find(is_free);
        Preset {
            own_id: own_id.unwrap_or_default(),
            ..preset
        }
    }

    /// The LoRA adapters here that were made for the preset's kind of model.
    pub fn adapters(&self, preset: &Preset) -> Vec<String> {
        let Some(model) = self
            .traits(preset)
            .filter(|_| preset.engine == Engine::LlamaCpp)
        else {
            return Vec::new();
        };
        self.model_dirs(preset.engine)
            .iter()
            .flat_map(|dir| packs::scan(preset.engine, dir))
            .filter(|pack| pack.is_adapter)
            .filter(|pack| family::traits(&pack.path()).is_some_and(|t| t.adapts(&model)))
            .map(|pack| pack.file)
            .collect()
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

    /// Remove the presets `gone` says yes to. The selected one stays selected,
    /// or else the one that takes its place.
    pub fn without_presets(self, gone: impl Fn(&Preset) -> bool) -> Self {
        let before = &self.presets[..self.selected];
        let selected = before.iter().filter(|p| !gone(p)).count();
        let presets = self.presets.into_iter().filter(|p| !gone(p)).collect();
        Self {
            presets,
            selected,
            ..self
        }
        .normalised()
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
    use crate::gguf;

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
        // As it was called when this file was written.
        assert_eq!(config.model_id, "qwen-local");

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
    fn a_model_id_has_nothing_that_an_engine_splits_or_an_app_refuses() {
        assert!(is_model_id("qwen-local") && is_model_id("org/Model-1.5:q4"));
        for bad in ["", "a b", "a,b", "-a", "a\"b", &"a".repeat(65)] {
            assert!(!is_model_id(bad), "{bad}");
        }
    }

    #[test]
    fn one_preset_has_the_shared_name_and_others_their_own() {
        let named = |name: &str, own_id: &str| Preset {
            name: name.into(),
            own_id: own_id.into(),
            ..Preset::default()
        };
        let config = Config {
            presets: vec![
                named("own", "small"),
                named("a", ""),
                named("b", " "),
                named("twice", "small"),
                named("bad", "a b"),
            ],
            last_run: Some("b".into()),
            ..Config::default()
        };
        let names = |config: &Config| {
            let beside = config.beside().into_iter().map(|p| p.name.clone());
            (
                config.main_preset().name.clone(),
                beside.collect::<Vec<_>>(),
            )
        };
        assert_eq!(names(&config), ("b".into(), vec!["own".into()]));
        let selected = config.clone().with_selected(1);
        assert_eq!(names(&selected).0, "a");
        // On request the one that ran last goes on.
        let on_demand = Config {
            on_demand: true,
            ..selected
        };
        assert_eq!(names(&on_demand).0, "b");
        let found = |id: &str| config.preset_for(id).map(|p| p.name.as_str());
        assert_eq!(found("small"), Some("own"));
        assert_eq!(found("local-model"), Some("b"));
        assert_eq!((found("bad"), found("a b")), (None, None));
    }

    #[test]
    fn a_model_that_does_not_chat_gets_a_name_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            models_folder: Some(dir.path().into()),
            ..Config::default()
        };
        let own = config.models_dir(Engine::LlamaCpp);
        fs::create_dir_all(&own).unwrap();
        let write = |name: &str, bytes| fs::write(own.join(name), bytes).unwrap();
        write("e.gguf", gguf::tests::file("bert", &[("pooling_type", 1)]));
        write("m.gguf", gguf::tests::file("qwen35", &[]));
        write("lora.gguf", gguf::tests::adapter("qwen35"));
        write("other.gguf", gguf::tests::adapter("llama"));
        let preset = |model: &str| Preset::default().with_model(Engine::LlamaCpp, model.into());
        let first = config.with_own_id(preset("e.gguf"));
        assert_eq!(first.own_id, "local-embed");
        let config = config.with_added(first);
        assert_eq!(config.with_own_id(preset("e.gguf")).own_id, "local-embed-2");
        assert_eq!(config.with_own_id(preset("m.gguf")).own_id, "");
        // Another model in the same preset.
        let chat = |own_id: &str| {
            let preset = Preset {
                own_id: own_id.into(),
                ..preset("m.gguf")
            };
            config.with_own_id(preset).own_id
        };
        let now = ["local-embed", "local-embed-2", "local-embed-x", "mine"].map(chat);
        assert_eq!(now, ["", "", "local-embed-x", "mine"]);
        assert_eq!(config.adapters(&preset("m.gguf")), ["lora.gguf"]);
        assert!(config.adapters(&Preset::default()).is_empty());
    }

    #[test]
    fn a_managed_engine_does_not_move_the_models() {
        let own = Config::default();
        let managed = own
            .clone()
            .with_managed(Engine::Ninfer, Some("1.0".into()))
            .with_managed(Engine::Ninfer, Some("1.1".into()));
        assert_eq!(managed.managed_version(Engine::Ninfer), Some("1.1"));
        assert!(managed.engine_dir(Engine::Ninfer).ends_with("ninfer/1.1"));
        assert_eq!(
            managed.models_dir(Engine::Ninfer),
            own.models_dir(Engine::Ninfer)
        );
        assert_eq!(managed.with_managed(Engine::Ninfer, None), own);
    }

    #[test]
    fn one_folder_for_all_still_finds_what_is_elsewhere() {
        let dir = tempfile::tempdir().unwrap();
        let (old, all) = (dir.path().join("old"), dir.path().join("all"));
        fs::create_dir(&old).unwrap();
        fs::write(old.join("m.basalt"), "").unwrap();
        let before = Config {
            basalt_models_dir: old.clone(),
            ..Config::default()
        };
        let config = before.clone().with_models_folder(Some(all.clone()));
        assert_eq!(config.models_dir(Engine::Basalt), all.join("basalt"));
        assert_eq!(config.models_dir(Engine::NinferAll), all.join("ninfer-all"));
        assert_eq!(
            config.model_path(Engine::Basalt, "m.basalt"),
            old.join("m.basalt")
        );
        // The others were empty, so there is nothing to look for in them.
        assert_eq!(config.model_folders.len(), 1);
        assert_eq!(config.with_models_folder(None), before);
    }

    #[test]
    fn removing_several_presets_keeps_the_selected_one() {
        let named = |name: &str| Preset {
            name: name.into(),
            ..Preset::default()
        };
        let config = Config {
            presets: ["a", "x", "b", "x", "c"].map(named).into(),
            ..Config::default()
        };
        let selected_after = |ix| {
            let left = config
                .clone()
                .with_selected(ix)
                .without_presets(|p| p.name == "x");
            assert_eq!(left.presets.len(), 3);
            left.preset().name.clone()
        };
        assert_eq!([0, 1, 2, 4].map(selected_after), ["a", "b", "b", "c"]);
        // There is always one left to show.
        assert_eq!(config.without_presets(|_| true).presets.len(), 1);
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
