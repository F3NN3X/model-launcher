//! Strata's models: its own list of them, fetching one, and the files that one
//! is made of.
//!
//! Strata knows by itself what its models need and how each is run, so this
//! asks it, through `strata_run.py`. A model that is here has a file with its
//! settings, `strata-<id>.json`, which stands for it everywhere in this app.

use std::{
    collections::HashSet,
    fs,
    path::{Component, Path, PathBuf},
    process::Command,
    sync::atomic::Ordering::Relaxed,
};

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;

use crate::{
    files,
    fit::Fit,
    packs,
    process::{self, Ended},
    transfer::{self, Control, End},
};

const SCRIPT: &str = include_str!("strata_run.py");
/// How many of its last words are told when it fails.
const LAST_LINES: usize = 4;

/// One version of a model that Strata offers.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Model {
    /// The file with its settings, once it is here.
    pub file: String,
    pub family: String,
    pub name: String,
    pub about: String,
    /// With all that goes with it, such as its image reader.
    download_gb: f64,
    vram_gb: f64,
    ram_gb: f64,
    verdict: String,
    files: Vec<PathBuf>,
}

impl Model {
    pub fn bytes(&self) -> u64 {
        (self.download_gb * 1e9) as u64
    }

    /// Strata's estimate for this PC.
    pub fn fit(&self) -> (Fit, String) {
        let (vram, ram) = (self.vram_gb, self.ram_gb);
        match self.verdict.as_str() {
            "no" => (Fit::No, "Strata says that it does not fit this PC".into()),
            "slower" => (
                Fit::Maybe,
                "Needs more memory than this PC has, so it reads from the SSD, which is slow"
                    .into(),
            ),
            _ if ram > 0. => (
                Fit::Maybe,
                format!("Uses the card and about {ram:.0} GB of RAM, which is slower"),
            ),
            "fits" => (
                Fit::Works,
                format!("Uses about {vram:.0} GB of video memory"),
            ),
            _ => (Fit::Maybe, "Tight: close other programs first".into()),
        }
    }
}

fn script() -> PathBuf {
    files::local().join("ModelLauncher").join("strata_run.py")
}

/// Where Strata keeps what it knows, apart from an app of its own.
fn home() -> PathBuf {
    files::local().join("ModelLauncher").join("strata")
}

pub fn python(dir: &Path) -> PathBuf {
    dir.join("python").join("python.exe")
}

/// Put the script in place that everything here runs.
pub fn prepare() -> Result<()> {
    files::write_atomic(&script(), SCRIPT)
}

/// The arguments for `action`, without those for the model.
pub fn args(action: &str) -> Vec<String> {
    vec![
        script().to_string_lossy().into(),
        action.into(),
        "--home".into(),
        home().to_string_lossy().into(),
    ]
}

fn command(dir: &Path, action: &str) -> Command {
    let mut command = Command::new(python(dir));
    command
        .args(args(action))
        .current_dir(dir)
        .env("PYTHONUTF8", "1");
    command
}

/// The models that the Strata in `dir` offers, for the folder `models`.
pub fn list(dir: &Path, models: &Path) -> Result<Vec<Model>> {
    prepare()?;
    let mut command = command(dir, "list");
    command.arg("--models").arg(models);
    let mut answer = None;
    let ended = process::run(
        command,
        || false,
        |line| {
            answer = serde_json::from_str(line).ok().or(answer.take());
        },
    )?;
    answer.with_context(|| why(&ended))
}

/// A line of `strata_run.py fetch`.
#[derive(Deserialize)]
struct Step {
    text: String,
    percent: Option<f64>,
}

/// Let the Strata in `dir` load `model` into the folder `models`, with the engine
/// for it. It carries on where it was, and checks what it loads.
pub fn fetch(dir: &Path, model: &Model, models: &Path, control: &Control) -> Result<End> {
    prepare()?;
    let mut command = command(dir, "fetch");
    command.arg("--file").arg(models.join(&model.file));
    let stop = || control.stop.load(Relaxed);
    let ended = process::run(command, stop, |line| {
        let Ok(step) = serde_json::from_str::<Step>(line) else {
            return;
        };
        if let Some(percent) = step.percent {
            let done = model.bytes() as f64 * percent.clamp(0., 100.) / 100.;
            control.done.store(done as u64, Relaxed);
        }
        control.say(step.text);
    })?;
    match ended {
        Ended::Stopped => Ok(End::Stopped),
        Ended::Exited { code: Some(0), .. } => {
            let noted = serde_json::to_string(&model.files)?;
            files::write_atomic(&note_of(&models.join(&model.file)), &noted)?;
            Ok(End::Finished)
        }
        ended => bail!(why(&ended)),
    }
}

/// Where the files that a model was loaded as are noted: Strata makes others of
/// some, and its settings then only name those.
fn note_of(config: &Path) -> PathBuf {
    config.with_extension("files")
}

fn why(ended: &Ended) -> String {
    let Ended::Exited { errors, .. } = ended else {
        return "It was stopped".into();
    };
    // What the script itself says comes last.
    if let Some(why) = errors.iter().rev().find_map(|l| l.strip_prefix("error: ")) {
        return why.into();
    }
    let last = &errors[errors.len().saturating_sub(LAST_LINES)..];
    match last {
        [] => "Strata ended without a word".into(),
        last => format!("Strata failed: {}", last.join(" ")),
    }
}

/// Delete what was loaded of `model`, but not what others in `models` use.
pub fn discard(model: &Model, models: &Path) -> Result<()> {
    let used = used_in(models, None);
    let loaded = model.files.iter().filter(|file| is_inside(file, models));
    for file in loaded.filter(|file| !used.contains(&key(file))) {
        for path in with_notes(file) {
            transfer::remove(&path)?;
        }
    }
    Ok(())
}

/// Whether `file` has the settings of a model.
pub fn is_model(file: &str) -> bool {
    let file = file.to_lowercase();
    file.starts_with("strata-")
        && file.ends_with(".json")
        && !file.ends_with(".shared-settings.json")
}

/// The files of the model with its settings at `config`, also those that others
/// use too. Strata may name any file of the PC there; only those beside the
/// settings are the app's to touch.
pub fn files_of(config: &Path) -> Vec<PathBuf> {
    let Some(models) = config.parent() else {
        return Vec::new();
    };
    let mut named = Vec::new();
    for source in [config, &note_of(config)] {
        let text = fs::read(source).ok();
        let value = text.and_then(|text| serde_json::from_slice(&text).ok());
        collect(&value.unwrap_or_default(), &mut named);
    }
    let mut found: Vec<PathBuf> = named
        .iter()
        .filter(|path| is_inside(path, models))
        .flat_map(|path| match made_folder(path, models) {
            Some(folder) => files_in(&folder),
            None if path.is_dir() => Vec::new(),
            None => packs::files_of(path),
        })
        .collect();
    found.sort();
    found.dedup();
    found
}

/// Their size together.
pub fn size_of(config: &Path) -> u64 {
    sizes(&files_of(config))
}

/// The files that no other model uses, and what deleting them frees.
pub fn own_files(config: &Path) -> (Vec<PathBuf>, u64) {
    let models = config.parent().unwrap_or(config);
    let used = used_in(models, Some(config));
    let mut own = files_of(config);
    own.retain(|file| !used.contains(&key(file)));
    let bytes = sizes(&own);
    (own, bytes)
}

/// Delete the model with its settings at `config`.
pub fn delete(config: &Path) -> Result<()> {
    let (own, _) = own_files(config);
    // The largest goes first: while the engine has it open, none is deleted.
    let size = |file: &PathBuf| file.metadata().map_or(0, |meta| meta.len());
    let mut own: Vec<_> = own.into_iter().map(|file| (size(&file), file)).collect();
    own.sort_by(|a, b| b.cmp(a));
    for path in own.iter().flat_map(|(_, file)| with_notes(file)) {
        transfer::remove(&path)?;
    }
    let models = config.parent().unwrap_or(config);
    for (_, file) in &own {
        // Those that are empty now, up to the folder of all.
        let folders = file.ancestors().skip(1).take_while(|dir| *dir != models);
        for folder in folders.filter(|dir| is_inside(dir, models)) {
            if fs::remove_dir(folder).is_err() {
                break;
            }
        }
    }
    let name = config.file_stem().unwrap_or_default().to_string_lossy();
    let start = name.replacen("strata-", "run-", 1);
    transfer::remove(&config.with_file_name(format!("{start}.bat")))?;
    transfer::remove(&config.with_extension("log"))?;
    transfer::remove(&note_of(config))?;
    transfer::remove(config)
}

/// The files that the models in `models` use, but for `except`.
fn used_in(models: &Path, except: Option<&Path>) -> HashSet<String> {
    let entries = fs::read_dir(models).into_iter().flatten().flatten();
    entries
        .filter(|entry| entry.file_name().to_str().is_some_and(is_model))
        .map(|entry| entry.path())
        .filter(|path| Some(path.as_path()) != except)
        .flat_map(|path| files_of(&path))
        .map(|file| key(&file))
        .collect()
}

/// The same for a file however its path is written.
fn key(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").to_lowercase()
}

fn is_inside(path: &Path, models: &Path) -> bool {
    let climbs = path.components().any(|part| part == Component::ParentDir);
    !climbs && Path::new(&key(path)).starts_with(key(models))
}

/// The folder that Strata made for one thing, if `path` is in or is it: such as
/// `packs\<model>` or `models\<family>\<drafter>`.
fn made_folder(path: &Path, models: &Path) -> Option<PathBuf> {
    let depth = models.components().count();
    let mut parts = path.components().skip(depth);
    let kind = parts.next()?.as_os_str().to_str()?.to_lowercase();
    let folder = models.join(&kind).join(parts.next()?);
    match kind.as_str() {
        "packs" => Some(folder),
        // That of a family has the files of many.
        "models" => Some(folder.join(parts.next()?)).filter(|folder| folder.is_dir()),
        _ => Some(folder).filter(|folder| folder.is_dir()),
    }
}

fn files_in(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .flat_map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => files_in(&entry.path()),
            Ok(kind) if kind.is_file() => vec![entry.path()],
            _ => Vec::new(),
        })
        .collect()
}

/// `file` with what Strata notes beside it, also while it loads it.
fn with_notes(file: &Path) -> [PathBuf; 6] {
    [
        "",
        ".done",
        ".prepared.json",
        ".part",
        ".part.chunks",
        ".part.src",
    ]
    .map(|end| {
        let mut path = file.as_os_str().to_owned();
        path.push(end);
        path.into()
    })
}

fn sizes(files: &[PathBuf]) -> u64 {
    let sizes = files.iter().filter_map(|file| file.metadata().ok());
    sizes.map(|meta| meta.len()).sum()
}

fn collect(value: &serde_json::Value, found: &mut Vec<PathBuf>) {
    match value {
        serde_json::Value::String(text) if Path::new(text).is_absolute() => {
            found.push(text.into());
        }
        serde_json::Value::Array(items) => items.iter().for_each(|item| collect(item, found)),
        serde_json::Value::Object(items) => items.values().for_each(|item| collect(item, found)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A model with a file of its own, one shared with the others, and a pack.
    fn model(models: &Path, id: &str, outside: &Path) -> PathBuf {
        let own = models.join("models").join("f").join(format!("{id}.gguf"));
        let shared = models.join("models").join("f").join("table.gguf");
        let pack = models.join("packs").join(id).join("tokenizer");
        write(&own, "12345");
        write(&own.with_extension("gguf.done"), "1");
        write(&shared, "123");
        write(&pack.join("vocab.json"), "12");
        // What the pack was made of, and a folder that all use.
        let source = models
            .join("models")
            .join("f")
            .join(format!("{id}-source.gguf"));
        write(&source, "1234567");
        let noted = serde_json::to_string(&[&source, &shared]).unwrap();
        write(&models.join(format!("strata-{id}.files")), &noted);
        let drafter = models.join("models").join("f").join("mtp");
        write(&drafter.join("dense.bin"), "1");
        let settings = serde_json::json!({
            "args": ["--model", own, "--ctx", "32768", "--table", shared, "--other", outside],
            "cwd": outside.parent(),
            "mtp": drafter,
            "folder": models.join("models").join("f"),
            "tokenizer": pack,
        });
        let config = models.join(format!("strata-{id}.json"));
        write(&config, &settings.to_string());
        write(&models.join(format!("run-{id}.bat")), "");
        config
    }

    #[test]
    fn a_model_goes_with_its_files_and_leaves_those_of_others() {
        let dir = tempfile::tempdir().unwrap();
        let models = dir.path().join("models here");
        let outside = dir.path().join("mine.gguf");
        write(&outside, "mine");
        let (a, b) = (model(&models, "a", &outside), model(&models, "b", &outside));
        assert_eq!(size_of(&a), 5 + 3 + 2 + 7 + 1);
        assert_eq!(own_files(&a).1, 5 + 2 + 7);

        delete(&a).unwrap();
        assert!(!models.join("strata-a.files").exists());
        assert!(!a.exists() && !models.join("run-a.bat").exists());
        assert!(!models.join("packs").join("a").exists());
        assert!(!models.join("models").join("f").join("a.gguf.done").exists());
        assert!(outside.is_file(), "a file elsewhere is not Strata's");
        assert_eq!(size_of(&b), 5 + 3 + 2 + 7 + 1);

        delete(&b).unwrap();
        assert!(!models.join("models").exists() && models.is_dir());
    }

    #[test]
    fn a_path_that_climbs_out_is_not_inside() {
        let models = Path::new(r"D:\models\strata");
        assert!(is_inside(Path::new(r"d:/Models/strata/a.gguf"), models));
        assert!(!is_inside(Path::new(r"D:\models\strata\..\a.gguf"), models));
        assert!(!is_inside(
            Path::new(r"D:\models\strata-relic\a.gguf"),
            models
        ));
    }

    #[test]
    fn what_was_loaded_is_discarded_but_not_what_others_use() {
        let dir = tempfile::tempdir().unwrap();
        let models = dir.path();
        model(models, "a", &models.join("x"));
        let file = |name: &str| models.join("models").join("f").join(name);
        write(&file("b.gguf.part"), "1");
        write(&file("b.gguf.part.chunks"), "1");
        let wanted = Model {
            file: "strata-b.json".into(),
            family: "F".into(),
            name: "B".into(),
            about: String::new(),
            download_gb: 1.,
            vram_gb: 1.,
            ram_gb: 0.,
            verdict: "fits".into(),
            files: vec![file("b.gguf"), file("table.gguf")],
        };
        discard(&wanted, models).unwrap();
        assert!(!file("b.gguf.part").exists() && !file("b.gguf.part.chunks").exists());
        assert!(file("table.gguf").is_file());
        assert_eq!(wanted.fit().0, Fit::Works);
        let mixed = Model {
            ram_gb: 8.,
            ..wanted
        };
        assert_eq!(mixed.fit().0, Fit::Maybe);
    }

    #[test]
    fn only_settings_of_models_stand_for_one() {
        assert!(is_model("strata-glimmer-q8_0.json"));
        assert!(!is_model("strata-glimmer.shared-settings.json"));
        assert!(!is_model("run-glimmer.bat") && !is_model("settings.json"));
    }

    #[test]
    fn a_failure_says_what_the_script_said() {
        let ended = |errors: &[&str]| Ended::Exited {
            code: Some(1),
            errors: errors.iter().map(|line| line.to_string()).collect(),
        };
        assert_eq!(why(&ended(&["x", "error: No room.", "y"])), "No room.");
        assert_eq!(why(&ended(&["a", "b"])), "Strata failed: a b");
    }
}
