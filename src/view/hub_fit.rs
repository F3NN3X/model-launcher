//! Which of the models on Hugging Face run on this PC. That takes the sizes of
//! their files, which only come one repository at a time, so they are read in
//! the background and kept for the next time.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
    time::Duration,
};

use gpui_kit::{AppContext as _, Context, Hsla};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::{Launcher, Page, hub_page::Answer};
use crate::{
    engine::Engine,
    files,
    fit::{self, Fit, Pc},
    hub::{self, Hardware, Repo},
    launch, packs,
    transfer::Wanted,
    ui,
};

/// Repositories asked for at the same time.
const AT_ONCE: usize = 8;
/// Between them once few requests are left.
const WAIT: Duration = Duration::from_secs(60);

#[derive(Clone, Serialize, Deserialize)]
struct Listed {
    /// When the repository was last changed, to know if this is still so.
    at: String,
    files: Vec<Wanted>,
}

#[derive(Default)]
pub(super) struct Sizes {
    known: HashMap<String, Listed>,
    failed: HashSet<String>,
    /// The format of each file that was looked into, by its SHA-256.
    formats: HashMap<String, Option<u16>>,
    pub busy: bool,
    reading_formats: bool,
    pub waiting: bool,
}

fn path() -> PathBuf {
    files::local().join("ModelLauncher").join("hub-files.json")
}

fn formats_path() -> PathBuf {
    files::local()
        .join("ModelLauncher")
        .join("hub-formats.json")
}

fn load<T: DeserializeOwned + Default>(path: PathBuf) -> T {
    // Without the file, or with a damaged one, it is only read again.
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

impl Sizes {
    pub fn load() -> Self {
        Self {
            known: load(path()),
            formats: load(formats_path()),
            ..Self::default()
        }
    }

    fn save(&self) {
        if let Ok(text) = serde_json::to_string(&self.known) {
            let _ = files::write_atomic(&path(), &text);
        }
    }

    fn save_formats(&self) {
        if let Ok(text) = serde_json::to_string(&self.formats) {
            let _ = files::write_atomic(&formats_path(), &text);
        }
    }

    pub fn files(&self, engine: Engine, repo: &Repo) -> Option<&Vec<Wanted>> {
        let listed = self.known.get(&key(engine, &repo.id))?;
        (listed.at == repo.last_modified).then_some(&listed.files)
    }

    /// The files of the repository `id`, as they were when last asked for.
    pub fn of_repo(&self, engine: Engine, id: &str) -> Option<&Vec<Wanted>> {
        Some(&self.known.get(&key(engine, id))?.files)
    }

    pub fn insert(&mut self, engine: Engine, repo: &Repo, files: Vec<Wanted>) {
        let at = repo.last_modified.clone();
        self.known
            .insert(key(engine, &repo.id), Listed { at, files });
    }

    pub fn is_missing(&self, engine: Engine, repo: &Repo) -> bool {
        self.files(engine, repo).is_none() && !self.failed.contains(&key(engine, &repo.id))
    }
}

/// Both ninfers use the same files.
fn key(engine: Engine, id: &str) -> String {
    match engine {
        // The same files as llama.cpp, but not all of them.
        Engine::Relic => format!("relic:{id}"),
        Engine::Strata => format!("strata:{id}"),
        _ => format!("{}:{id}", engine.extension()),
    }
}

pub(super) fn color(fit: Fit) -> Hsla {
    match fit {
        Fit::Works => ui::color::positive(),
        Fit::Maybe => ui::color::accent(),
        Fit::No => ui::color::negative(),
    }
}

impl Launcher {
    /// This PC, once it has been looked at. The inner one is empty without an
    /// NVIDIA card.
    pub(super) fn pc(&self, cx: &gpui_kit::App) -> Option<Option<Pc>> {
        let monitor = self.monitor.read(cx);
        monitor.is_ready().then(|| monitor.memory().pc)
    }

    /// How the best file of `repo` fits, as far as that is known.
    pub(super) fn repo_fit(&self, repo: &Repo, cx: &gpui_kit::App) -> Option<Fit> {
        let (engine, pc) = (self.hub.engine, self.pc(cx)?);
        self.hub
            .sizes
            .files(engine, repo)?
            .iter()
            .filter_map(|file| self.verdict_on(pc, file))
            .map(|(fit, _)| fit)
            .max()
    }

    /// How `file` fits, and why.
    pub(super) fn verdict(&self, file: &Wanted, cx: &gpui_kit::App) -> Option<(Fit, String)> {
        self.verdict_on(self.pc(cx)?, file)
    }

    fn verdict_on(&self, pc: Option<Pc>, file: &Wanted) -> Option<(Fit, String)> {
        let engine = self.hub.engine;
        let verdict = fit::judge(engine, &file.repo, &file.path, file.size(), pc)?;
        // Whatever its size, a file in another format does not start.
        match self.hub.sizes.formats.get(&file.sha256) {
            Some(version) if !launch::loads_version(engine, *version) => {
                Some((Fit::No, format!("It {}", launch::wrong_version(engine))))
            }
            _ => Some(verdict),
        }
    }

    /// Learn where the models here came from, from the sizes kept from before.
    pub(super) fn learn_from_sizes(&mut self) {
        for engine in Engine::ALL {
            let kind = key(engine, "");
            let known = self.hub.sizes.known.iter();
            let files: Vec<Wanted> = known
                .filter(|(key, _)| key.starts_with(&kind))
                .flat_map(|(_, listed)| listed.files.iter().cloned())
                .collect();
            self.learn_origins(engine, &files);
        }
    }

    /// Look into the files of the models in view, as only their first bytes
    /// tell which versions of ninfer load them.
    pub(super) fn read_formats(&mut self, cx: &mut Context<Self>) {
        if self.hub.sizes.reading_formats || !self.hub.engine.is_ninfer() {
            return;
        }
        self.hub.sizes.reading_formats = true;
        cx.spawn(async move |this, cx| {
            // Those that could not be read, to not ask for them again now.
            let mut failed = HashSet::new();
            loop {
                let next = this.update(cx, |this, cx| {
                    let next = this.next_to_look_into(&failed, cx);
                    if next.is_empty() {
                        this.hub.sizes.reading_formats = false;
                        this.hub.sizes.save_formats();
                    }
                    next
                });
                let Ok(files) = next else { return };
                if files.is_empty() {
                    return;
                }
                let read = cx
                    .background_spawn(async move {
                        at_once(files, |file| {
                            hub::head(file).ok().map(|h| launch::version(&h))
                        })
                    })
                    .await;
                let updated = this.update(cx, |this, cx| {
                    for (file, version) in read {
                        match version {
                            Some(version) => {
                                this.hub.sizes.formats.insert(file.sha256, version);
                            }
                            None => {
                                failed.insert(file.sha256);
                            }
                        }
                    }
                    cx.notify();
                });
                if updated.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn next_to_look_into(&self, failed: &HashSet<String>, cx: &gpui_kit::App) -> Vec<Wanted> {
        let (engine, sizes) = (self.hub.engine, &self.hub.sizes);
        let Answer::Here(repos) = &self.hub.repos else {
            return Vec::new();
        };
        if !matches!(self.page, Page::Hub | Page::Guide) || !engine.is_ninfer() {
            return Vec::new();
        }
        self.matching(repos, cx)
            .take(self.hub.rows)
            .filter_map(|repo| sizes.files(engine, repo))
            .flatten()
            .filter(|file| !packs::is_table(&file.path))
            .filter(|f| !sizes.formats.contains_key(&f.sha256) && !failed.contains(&f.sha256))
            .take(AT_ONCE)
            .cloned()
            .collect()
    }

    /// Read the sizes of the models on the page that are not known yet.
    pub(super) fn read_sizes(&mut self, cx: &mut Context<Self>) {
        if self.hub.sizes.busy {
            return;
        }
        self.hub.sizes.busy = true;
        cx.spawn(async move |this, cx| {
            loop {
                let next = this.update(cx, |this, cx| {
                    let next = this.next_to_size(cx);
                    if next.is_empty() {
                        this.hub.sizes.busy = false;
                        this.hub.sizes.waiting = false;
                        this.hub.sizes.save();
                        this.read_formats(cx);
                        cx.notify();
                    }
                    (this.hub.engine, next)
                });
                let Ok((engine, repos)) = next else { return };
                if repos.is_empty() {
                    return;
                }
                let read = cx
                    .background_spawn(async move {
                        at_once(repos, |repo| hub::files(engine, &repo.id).ok())
                    })
                    .await;
                let low = hub::is_running_low();
                let updated = this.update(cx, |this, cx| {
                    for (repo, files) in read {
                        match files {
                            Some(files) => {
                                this.learn_origins(engine, &files);
                                this.hub.sizes.insert(engine, &repo, files);
                            }
                            // With none left, it is asked for again later.
                            None if low => {}
                            None => {
                                this.hub.sizes.failed.insert(key(engine, &repo.id));
                            }
                        }
                    }
                    this.hub.sizes.waiting = low;
                    if low {
                        this.hub.sizes.save();
                    }
                    cx.notify();
                });
                if updated.is_err() {
                    return;
                }
                if low {
                    cx.background_executor().timer(WAIT).await;
                }
            }
        })
        .detach();
    }

    fn next_to_size(&self, cx: &gpui_kit::App) -> Vec<Repo> {
        let Answer::Here(repos) = &self.hub.repos else {
            return Vec::new();
        };
        if !matches!(self.page, Page::Hub | Page::Guide) {
            return Vec::new();
        }
        // Filtering by it takes all of them, and otherwise those in view do.
        let rows = match self.hub.filter.hardware {
            Hardware::Any => self.hub.rows,
            _ => usize::MAX,
        };
        self.matching(repos, cx)
            .take(rows)
            .filter(|repo| self.hub.sizes.is_missing(self.hub.engine, repo))
            .take(AT_ONCE)
            .cloned()
            .collect()
    }
}

/// Each of `things` with what `read` makes of it, on a thread of its own.
fn at_once<T: Send, R: Send>(things: Vec<T>, read: impl Fn(&T) -> R + Sync) -> Vec<(T, R)> {
    let read = &read;
    std::thread::scope(|scope| {
        let reads: Vec<_> = things
            .into_iter()
            .map(|thing| {
                scope.spawn(move || {
                    let found = read(&thing);
                    (thing, found)
                })
            })
            .collect();
        reads
            .into_iter()
            .filter_map(|read| read.join().ok())
            .collect()
    })
}
