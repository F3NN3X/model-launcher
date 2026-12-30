//! Bringing large files in: downloads that can be stopped and carried on, and
//! moves to another drive. Both only give a file its name once it is complete.

use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write as _},
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::{files, packs};

/// Holds incomplete files, inside the models folder: the same drive, but
/// not where models are looked for.
pub const UNFINISHED: &str = ".model-launcher";
const BUFFER: usize = 1 << 20;
/// Tries in a row that bring nothing, before a download gives up.
const TRIES: u32 = 6;

/// A file on Hugging Face, and the name it gets here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wanted {
    pub repo: String,
    pub path: String,
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
    /// A newer version, which takes the place of the file that has its name.
    #[serde(default)]
    pub replaces: bool,
    /// The parts after this one, if the model is in several files. Their names
    /// follow from this one's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub later: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub bytes: u64,
    pub sha256: String,
}

impl Wanted {
    /// Of all its files.
    pub fn size(&self) -> u64 {
        self.bytes + self.later.iter().map(|part| part.bytes).sum::<u64>()
    }

    /// Whether both are the same version of a file.
    pub fn is_same_version(&self, other: &Self) -> bool {
        self.sha256 == other.sha256 && self.later == other.later
    }

    /// Each of its files by itself.
    fn files(&self) -> Vec<Self> {
        let first = Self {
            later: Vec::new(),
            ..self.clone()
        };
        let names = packs::later_parts(&self.file)
            .into_iter()
            .zip(packs::later_parts(&self.path));
        let later = names.zip(&self.later).map(|((file, path), part)| Self {
            file,
            path,
            bytes: part.bytes,
            sha256: part.sha256.clone(),
            ..first.clone()
        });
        std::iter::once(first.clone()).chain(later).collect()
    }

    /// The same file under a name that no other owner's file has.
    pub fn with_owner(&self) -> Self {
        let owner = self.repo.split('/').next().unwrap_or_default();
        Self {
            file: format!("{owner}-{}", self.file),
            ..self.clone()
        }
    }

    /// The same file, to replace the one here that is called `file`.
    pub fn in_place_of(&self, file: &str) -> Self {
        Self {
            file: file.into(),
            replaces: true,
            ..self.clone()
        }
    }

    /// Named after the contents too, so a changed file starts from nothing.
    fn unfinished(&self, dir: &Path, extension: &str) -> PathBuf {
        let version = self.sha256.get(..8).unwrap_or(&self.sha256);
        dir.join(UNFINISHED)
            .join(format!("{}.{version}.{extension}", self.file))
    }

    fn part(&self, dir: &Path) -> PathBuf {
        self.unfinished(dir, "part")
    }

    /// What the part is of, to carry on after the app was closed.
    fn note(&self, dir: &Path) -> PathBuf {
        self.unfinished(dir, "json")
    }
}

/// An error that trying again does not help.
#[derive(Debug)]
pub struct Permanent(pub String);

impl std::fmt::Display for Permanent {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Permanent {}

/// Shared between the thread doing the work and the window.
#[derive(Default)]
pub struct Control {
    pub done: AtomicU64,
    /// Bytes of the files that came before this one in the same job.
    pub before: AtomicU64,
    pub checking: AtomicBool,
    /// Unpacking and setting up, which cannot be stopped.
    pub setting_up: AtomicBool,
    pub stop: AtomicBool,
    /// What another program that does the work says it is doing.
    note: Mutex<String>,
}

impl Control {
    /// A file of `bytes` is complete, and the next one begins.
    pub fn begin_next(&self, bytes: u64) {
        self.checking.store(false, Relaxed);
        self.before.fetch_add(bytes, Relaxed);
        self.done.store(0, Relaxed);
    }

    pub fn say(&self, note: String) {
        *self.note.lock().unwrap_or_else(PoisonError::into_inner) = note;
    }

    pub fn note(&self) -> String {
        let note = self.note.lock();
        note.unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn begin_setup(&self) {
        self.checking.store(false, Relaxed);
        self.setting_up.store(true, Relaxed);
    }
}

#[derive(Debug, PartialEq)]
pub enum End {
    Finished,
    Stopped,
}

/// How fast all downloads together may be.
pub struct Limit {
    /// Bytes per second; 0 for as fast as it goes.
    speed: AtomicU64,
    /// When the next bytes are due.
    next: Mutex<Option<Instant>>,
}

static LIMIT: Limit = Limit::none();

/// Limit all downloads to `speed` bytes per second, or not with 0.
pub fn set_speed_limit(speed: u64) {
    LIMIT.speed.store(speed, Relaxed);
}

impl Limit {
    const fn none() -> Self {
        Self {
            speed: AtomicU64::new(0),
            next: Mutex::new(None),
        }
    }

    /// Wait for as long as `bytes` take, unless the user stops it.
    fn wait(&self, bytes: u64, control: &Control) {
        let speed = self.speed.load(Relaxed);
        if speed == 0 {
            return;
        }
        let due = {
            let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
            let now = Instant::now();
            // Time in which nothing was loaded is not made up for.
            let start = next.map_or(now, |next| next.max(now));
            *next = Some(start + Duration::from_secs_f64(bytes as f64 / speed as f64));
            start
        };
        while !control.stop.load(Relaxed) && self.speed.load(Relaxed) != 0 {
            let left = due.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            thread::sleep(left.min(Duration::from_millis(200)));
        }
    }
}

/// Download `wanted` into `dir`, carrying on where an earlier try stopped.
/// `open` reads one of its files from a byte on. A model in several gets its
/// names once all of them are complete.
pub fn download(
    wanted: &Wanted,
    dir: &Path,
    control: &Control,
    open: impl Fn(&Wanted, u64) -> Result<Box<dyn Read>>,
    pause: Duration,
) -> Result<End> {
    let files = wanted.files();
    ensure!(
        files.len() == wanted.later.len() + 1,
        "{} is not named as a model in parts",
        wanted.file
    );
    let check_names = || {
        let mut targets = files.iter().map(|file| dir.join(&file.file));
        match targets.find(|target| !wanted.replaces && target.exists()) {
            Some(target) => bail!("{} already exists", target.display()),
            None => Ok(()),
        }
    };
    check_names()?;
    files::write_atomic(&wanted.note(dir), &serde_json::to_string(wanted)?)?;
    let mut before = control.before.load(Relaxed);
    for file in &files {
        control.before.store(before, Relaxed);
        if load(file, dir, control, &open, pause)? == End::Stopped {
            return Ok(End::Stopped);
        }
        before += file.bytes;
    }

    control.checking.store(true, Relaxed);
    for file in &files {
        let part = file.part(dir);
        let Some(sum) = sha256(&part, control)? else {
            return Ok(End::Stopped);
        };
        if part.metadata()?.len() != file.bytes || !sum.eq_ignore_ascii_case(&file.sha256) {
            remove(&part)?;
            if files.len() == 1 {
                discard(wanted, dir)?;
            }
            bail!("The file arrived damaged and was deleted. Download it again");
        }
    }
    check_names()?;
    for file in &files {
        let target = dir.join(&file.file);
        fs::rename(file.part(dir), &target).with_context(|| {
            let hint = if wanted.replaces {
                ". Stop the server if it uses this model, then try again"
            } else {
                ""
            };
            format!("{} could not be written{hint}", target.display())
        })?;
    }
    discard(wanted, dir)?;
    Ok(End::Finished)
}

/// Bring in all of `wanted`, one file, under the name it has until then.
fn load(
    wanted: &Wanted,
    dir: &Path,
    control: &Control,
    open: &impl Fn(&Wanted, u64) -> Result<Box<dyn Read>>,
    pause: Duration,
) -> Result<End> {
    let part = wanted.part(dir);
    let mut out = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&part)
        .with_context(|| format!("write {}", part.display()))?;
    let mut have = out.metadata()?.len();
    control.done.store(have, Relaxed);

    let mut failed = 0;
    while have < wanted.bytes {
        if control.stop.load(Relaxed) {
            return Ok(End::Stopped);
        }
        let before = have;
        let read = open(wanted, have).and_then(|source| {
            // Never more than the file has, whatever the server sends.
            let source = source.take(wanted.bytes - have);
            append(source, &mut out, &mut have, control, &LIMIT)
        });
        failed = if have > before { 0 } else { failed + 1 };
        let Err(err) = read else { continue };
        if failed >= TRIES || err.is::<Permanent>() {
            return Err(err);
        }
        thread::sleep(pause * 2u32.pow(failed));
    }
    out.sync_all()?;
    Ok(End::Finished)
}

/// Copy until the source ends or the user stops it. Only reading may be tried
/// again: a full disk stays full.
fn append(
    mut source: impl Read,
    out: &mut File,
    have: &mut u64,
    control: &Control,
    limit: &Limit,
) -> Result<()> {
    let mut buffer = vec![0; BUFFER];
    while !control.stop.load(Relaxed) {
        let read = match source.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) => return Err(err.into()),
        };
        out.write_all(&buffer[..read])
            .map_err(|err| Permanent(format!("The file could not be written: {err}")))?;
        *have += read as u64;
        control.done.store(*have, Relaxed);
        limit.wait(read as u64, control);
    }
    Ok(())
}

/// `None` when the user stopped it.
fn sha256(path: &Path, control: &Control) -> Result<Option<String>> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; BUFFER];
    loop {
        if control.stop.load(Relaxed) {
            return Ok(None);
        }
        match file.read(&mut buffer)? {
            0 => break,
            read => hash.update(&buffer[..read]),
        }
    }
    let sum = hash.finalize();
    Ok(Some(sum.iter().map(|byte| format!("{byte:02x}")).collect()))
}

/// Delete what an unfinished download has left in `dir`.
pub fn discard(wanted: &Wanted, dir: &Path) -> Result<()> {
    for file in wanted.files() {
        remove(&file.part(dir))?;
    }
    remove(&wanted.note(dir))?;
    // Fails while other downloads are in it.
    let _ = fs::remove_dir(dir.join(UNFINISHED));
    Ok(())
}

/// Delete the file, if there is one.
pub fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() != ErrorKind::NotFound => {
            Err(err).with_context(|| format!("delete {}", path.display()))
        }
        _ => Ok(()),
    }
}

/// The downloads into `dir` that were not finished, with the bytes they have.
/// Copies cut short by a crash are deleted; their originals are still there.
pub fn unfinished(dir: &Path) -> Vec<(Wanted, u64)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir.join(UNFINISHED))
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = entry.path();
        match path.extension().and_then(|ext| ext.to_str()) {
            Some("copy") => {
                let _ = fs::remove_file(&path);
            }
            Some("json") => {
                let wanted = fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| serde_json::from_str::<Wanted>(&text).ok())
                    // It names the files to write, so it must be one of ours.
                    .filter(|wanted| wanted.note(dir) == path)
                    .filter(|wanted| {
                        let mut sums = wanted.later.iter().flat_map(|part| part.sha256.bytes());
                        sums.all(|byte| byte.is_ascii_hexdigit())
                    });
                if let Some(wanted) = wanted {
                    let parts = wanted.files().into_iter().map(|file| file.part(dir));
                    let have = parts
                        .filter_map(|part| fs::metadata(part).ok())
                        .map(|meta| meta.len())
                        .sum();
                    found.push((wanted, have));
                }
            }
            _ => {}
        }
    }
    found
}

/// Move the model `from`, with all its parts, into `dir`. On another drive it
/// is copied, and the original only deleted once the copy is complete.
pub fn relocate(from: &Path, dir: &Path, control: &Control) -> Result<End> {
    let end = relocate_files(from, dir, control)?;
    let copy = packs::prepared(from);
    if end == End::Finished && packs::prepared_bytes(from) > 0 {
        let target = dir.join(from.file_name().unwrap_or_default());
        let target = packs::prepared(&target);
        let folder = target.parent().unwrap_or(dir);
        let moved = fs::create_dir_all(folder).and_then(|()| fs::rename(&copy, &target));
        if moved.is_err() {
            // It is made again there at the next start.
            let _ = fs::remove_dir_all(&copy);
        }
    }
    Ok(end)
}

fn relocate_files(from: &Path, dir: &Path, control: &Control) -> Result<End> {
    let mut moves = Vec::new();
    for from in packs::files_of(from) {
        let target = dir.join(from.file_name().context("the path has no file name")?);
        ensure!(!target.exists(), "{} already exists", target.display());
        moves.push((from, target));
    }
    ensure!(!moves.is_empty(), "{} was not found", from.display());
    for (ix, (from, target)) in moves.iter().enumerate() {
        match fs::rename(from, target) {
            Ok(()) => {}
            Err(err) if err.kind() == ErrorKind::CrossesDevices => {
                return copy_all(&moves, control);
            }
            Err(err) => {
                // A model is not left in two places.
                for (from, target) in &moves[..ix] {
                    let _ = fs::rename(target, from);
                }
                return Err(err).with_context(|| format!("move {}", from.display()));
            }
        }
    }
    Ok(End::Finished)
}

/// Copy the files to their new paths, then delete the originals.
fn copy_all(moves: &[(PathBuf, PathBuf)], control: &Control) -> Result<End> {
    let mut before = 0;
    for (ix, (from, target)) in moves.iter().enumerate() {
        control.before.store(before, Relaxed);
        let end = copy_over(from, target, control);
        if !matches!(end, Ok(End::Finished)) {
            for (_, target) in &moves[..ix] {
                remove(target)?;
            }
            return end;
        }
        before += target.metadata()?.len();
    }
    for (from, _) in moves {
        fs::remove_file(from).with_context(|| {
            format!("It was copied, but {} could not be deleted", from.display())
        })?;
    }
    Ok(End::Finished)
}

fn copy_over(from: &Path, target: &Path, control: &Control) -> Result<End> {
    let dir = target.parent().context("the path has no folder")?;
    let holding = dir.join(UNFINISHED);
    fs::create_dir_all(&holding).with_context(|| format!("create {}", holding.display()))?;
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".copy");
    let copy = holding.join(name);

    let copied = (|| {
        let source = File::open(from).with_context(|| format!("read {}", from.display()))?;
        let bytes = source.metadata()?.len();
        let mut out = File::create(&copy).with_context(|| format!("write {}", copy.display()))?;
        let mut have = 0;
        append(source, &mut out, &mut have, control, &Limit::none())?;
        if control.stop.load(Relaxed) {
            return Ok(End::Stopped);
        }
        out.sync_all()?;
        ensure!(have == bytes, "Only {have} of {bytes} bytes were copied");
        drop(out);
        ensure!(!target.exists(), "{} already exists", target.display());
        fs::rename(&copy, target).with_context(|| format!("write {}", target.display()))?;
        Ok(End::Finished)
    })();
    // Already renamed when it finished.
    remove(&copy)?;
    let _ = fs::remove_dir(&holding);
    copied
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    const TEXT: &[u8] = b"the quick brown fox jumps over the lazy dog";

    fn wanted(bytes: &[u8]) -> Wanted {
        let sum = Sha256::digest(bytes);
        Wanted {
            repo: "o/r".into(),
            path: "sub/m.basalt".into(),
            file: "m.basalt".into(),
            bytes: bytes.len() as u64,
            replaces: false,
            later: Vec::new(),
            sha256: sum.iter().map(|byte| format!("{byte:02x}")).collect(),
        }
    }

    #[test]
    fn the_copy_of_strata_relic_moves_with_its_model() {
        let dir = tempfile::tempdir().unwrap();
        let new = dir.path().join("new");
        fs::create_dir(&new).unwrap();
        let (from, other) = (dir.path().join("m.gguf"), dir.path().join("n.gguf"));
        for model in [&from, &other] {
            fs::write(model, TEXT).unwrap();
            fs::create_dir_all(packs::prepared(model)).unwrap();
            fs::write(packs::prepared(model).join("trunk40.gguf"), TEXT).unwrap();
        }
        relocate(&from, &new, &Control::default()).unwrap();
        assert!(!packs::prepared(&from).exists());
        assert!(packs::prepared_bytes(&new.join("m.gguf")) > 0);
        assert!(
            packs::prepared_bytes(&other) > 0,
            "that of another model stays"
        );
    }

    #[test]
    fn a_newer_version_takes_the_place_of_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("m.basalt"), "old").unwrap();
        let open = |from: u64| -> Result<Box<dyn Read>> { Ok(Box::new(&TEXT[from as usize..])) };
        let new = wanted(TEXT);
        assert!(get(&new, dir.path(), &Control::default(), open).is_err());
        let new = Wanted {
            replaces: true,
            ..new
        };
        let end = get(&new, dir.path(), &Control::default(), open).unwrap();
        assert_eq!(end, End::Finished);
        assert_eq!(fs::read(dir.path().join("m.basalt")).unwrap(), TEXT);
    }

    #[test]
    fn the_speed_limit_is_for_all_together() {
        let limit = Limit::none();
        limit.speed.store(1000, Relaxed);
        let started = Instant::now();
        thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    limit.wait(100, &Control::default());
                    limit.wait(100, &Control::default());
                });
            }
        });
        // The last of six pieces is due after the five before it.
        assert!(started.elapsed() >= Duration::from_millis(490));
    }

    /// Gives `text` in pieces of ten bytes, each followed by a dropped line.
    struct Flaky<'a>(&'a [u8]);

    impl Read for Flaky<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() {
                return Err(ErrorKind::ConnectionReset.into());
            }
            let len = self.0.len().min(10);
            buffer[..len].copy_from_slice(&self.0[..len]);
            self.0 = &[];
            Ok(len)
        }
    }

    fn get(
        wanted: &Wanted,
        dir: &Path,
        control: &Control,
        open: impl Fn(u64) -> Result<Box<dyn Read>>,
    ) -> Result<End> {
        download(wanted, dir, control, |_, from| open(from), Duration::ZERO)
    }

    #[test]
    fn a_dropped_connection_is_carried_on() {
        let dir = tempfile::tempdir().unwrap();
        let asked = RefCell::new(Vec::new());
        let end = get(&wanted(TEXT), dir.path(), &Control::default(), |from| {
            asked.borrow_mut().push(from);
            Ok(Box::new(Flaky(&TEXT[from as usize..])))
        });
        assert_eq!(end.unwrap(), End::Finished);
        assert_eq!(asked.into_inner(), [0, 10, 20, 30, 40]);
        assert_eq!(fs::read(dir.path().join("m.basalt")).unwrap(), TEXT);
        assert!(!dir.path().join(UNFINISHED).exists());
    }

    #[test]
    fn a_stopped_download_is_found_again_and_finished() {
        let dir = tempfile::tempdir().unwrap();
        let wanted = wanted(TEXT);
        let control = Control::default();
        let end = get(&wanted, dir.path(), &control, |from| {
            control.stop.store(from == 10, Relaxed);
            Ok(Box::new(Flaky(&TEXT[from as usize..])))
        });
        assert_eq!(end.unwrap(), End::Stopped);
        assert_eq!(unfinished(dir.path()), [(wanted.clone(), 10)]);

        let first = Cell::new(None);
        let end = get(&wanted, dir.path(), &Control::default(), |from| {
            first.set(first.get().or(Some(from)));
            Ok(Box::new(&TEXT[from as usize..]))
        });
        assert_eq!((end.unwrap(), first.get()), (End::Finished, Some(10)));
        assert!(unfinished(dir.path()).is_empty());
    }

    #[test]
    fn a_damaged_file_never_gets_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let end = get(&wanted(TEXT), dir.path(), &Control::default(), |_| {
            Ok(Box::new(&[0u8; 100][..]))
        });
        assert!(end.unwrap_err().to_string().contains("damaged"));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn it_gives_up_when_nothing_comes_and_at_once_when_that_is_final() {
        let dir = tempfile::tempdir().unwrap();
        let tries = |permanent: bool| {
            let count = Cell::new(0);
            let end = get(&wanted(TEXT), dir.path(), &Control::default(), |_| {
                count.set(count.get() + 1);
                match permanent {
                    true => Err(Permanent("gone".into()).into()),
                    false => bail!("no network"),
                }
            });
            assert!(end.is_err());
            count.get()
        };
        assert_eq!((tries(false), tries(true)), (TRIES, 1));
    }

    #[test]
    fn a_file_that_is_there_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other");
        fs::create_dir(&other).unwrap();
        fs::write(dir.path().join("m.basalt"), "mine").unwrap();
        fs::write(other.join("m.basalt"), "other").unwrap();
        let control = Control::default();
        assert!(get(&wanted(TEXT), dir.path(), &control, |_| bail!("asked")).is_err());
        assert!(relocate(&other.join("m.basalt"), dir.path(), &control).is_err());
        assert_eq!(fs::read(dir.path().join("m.basalt")).unwrap(), b"mine");
        assert_eq!(fs::read(other.join("m.basalt")).unwrap(), b"other");
    }

    #[test]
    fn a_copy_to_another_drive_only_then_deletes_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let (from, target) = (dir.path().join("m"), dir.path().join("new/m"));
        fs::write(&from, TEXT).unwrap();
        let stopped = Control::default();
        stopped.stop.store(true, Relaxed);
        let moves = [(from.clone(), target.clone())];
        assert_eq!(copy_all(&moves, &stopped).unwrap(), End::Stopped);
        assert!(from.exists() && !target.exists());

        let end = copy_all(&moves, &Control::default());
        assert_eq!(end.unwrap(), End::Finished);
        assert!(!from.exists() && !dir.path().join("new").join(UNFINISHED).exists());
        assert_eq!(fs::read(&target).unwrap(), TEXT);
    }

    /// The text in three files, and what each is asked for.
    fn in_parts() -> (Wanted, impl Fn(&Wanted, u64) -> Result<Box<dyn Read>>) {
        let pieces = [&TEXT[..15], &TEXT[15..30], &TEXT[30..]];
        let [first, later @ ..] = pieces.map(wanted);
        let later = later.map(|w| Part {
            bytes: w.bytes,
            sha256: w.sha256,
        });
        let whole = Wanted {
            path: "Q8/M-00001-of-00003.gguf".into(),
            file: "o-M-00001-of-00003.gguf".into(),
            later: later.into(),
            ..first
        };
        let open = move |file: &Wanted, from: u64| -> Result<Box<dyn Read>> {
            let ix: usize = file.path["Q8/M-".len()..][..5].parse()?;
            Ok(Box::new(Flaky(&pieces[ix - 1][from as usize..])))
        };
        (whole, open)
    }

    #[test]
    fn a_model_in_parts_gets_its_names_when_all_are_here() {
        let dir = tempfile::tempdir().unwrap();
        let (whole, open) = in_parts();
        assert_eq!(whole.size(), TEXT.len() as u64);
        let control = Control::default();
        let stop_in_second = |file: &Wanted, from: u64| {
            let is_second = file.path.contains("-00002-");
            control.stop.store(is_second && from == 0, Relaxed);
            open(file, from)
        };
        let end = download(&whole, dir.path(), &control, stop_in_second, Duration::ZERO);
        assert_eq!(end.unwrap(), End::Stopped);
        assert!(!dir.path().join(&whole.file).exists());
        // One note for all, with what the first two have.
        let have = unfinished(dir.path());
        assert_eq!(have.len(), 1);
        assert!(have[0].0 == whole && have[0].1 >= 15, "{have:?}");

        let control = Control::default();
        let end = download(&whole, dir.path(), &control, &open, Duration::ZERO);
        assert_eq!(end.unwrap(), End::Finished);
        let total = control.before.load(Relaxed) + control.done.load(Relaxed);
        assert_eq!(total, TEXT.len() as u64);
        let files = packs::files_of(&dir.path().join(&whole.file));
        let read: Vec<u8> = files.iter().flat_map(|f| fs::read(f).unwrap()).collect();
        assert_eq!((files.len(), &read[..]), (3, TEXT));
        assert!(!dir.path().join(UNFINISHED).exists());

        // They move together, or not at all.
        let new = dir.path().join("new");
        fs::create_dir(&new).unwrap();
        fs::write(new.join("o-M-00003-of-00003.gguf"), "mine").unwrap();
        assert!(relocate(&files[0], &new, &Control::default()).is_err());
        assert!(files.iter().all(|file| file.exists()));
        fs::remove_file(new.join("o-M-00003-of-00003.gguf")).unwrap();
        relocate(&files[0], &new, &Control::default()).unwrap();
        assert!(files.iter().all(|file| !file.exists()));
        assert_eq!(packs::files_of(&new.join(&whole.file)).len(), 3);
    }

    #[test]
    fn a_note_that_points_elsewhere_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let bad = Wanted {
            file: "../../evil.basalt".into(),
            ..wanted(TEXT)
        };
        fs::create_dir(dir.path().join(UNFINISHED)).unwrap();
        let note = dir.path().join(UNFINISHED).join("x.json");
        fs::write(note, serde_json::to_string(&bad).unwrap()).unwrap();
        assert!(unfinished(dir.path()).is_empty());
    }
}
