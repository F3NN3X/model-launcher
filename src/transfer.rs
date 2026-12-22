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

use crate::files;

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
}

impl Wanted {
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
    pub checking: AtomicBool,
    /// Unpacking and setting up, which cannot be stopped.
    pub setting_up: AtomicBool,
    pub stop: AtomicBool,
}

impl Control {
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
/// `open` reads it from a byte on.
pub fn download(
    wanted: &Wanted,
    dir: &Path,
    control: &Control,
    open: impl Fn(u64) -> Result<Box<dyn Read>>,
    pause: Duration,
) -> Result<End> {
    let target = dir.join(&wanted.file);
    let is_free = || wanted.replaces || !target.exists();
    ensure!(is_free(), "{} already exists", target.display());
    files::write_atomic(&wanted.note(dir), &serde_json::to_string(wanted)?)?;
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
        let read = open(have).and_then(|source| {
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
    drop(out);

    control.checking.store(true, Relaxed);
    let Some(sum) = sha256(&part, control)? else {
        return Ok(End::Stopped);
    };
    if have != wanted.bytes || !sum.eq_ignore_ascii_case(&wanted.sha256) {
        discard(wanted, dir)?;
        bail!("The file arrived damaged and was deleted. Download it again");
    }
    ensure!(is_free(), "{} already exists", target.display());
    fs::rename(&part, &target).with_context(|| {
        let hint = if wanted.replaces {
            ". Stop the server if it uses this model, then try again"
        } else {
            ""
        };
        format!("{} could not be written{hint}", target.display())
    })?;
    discard(wanted, dir)?;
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
    for path in [wanted.part(dir), wanted.note(dir)] {
        remove(&path)?;
    }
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
                    .filter(|wanted| wanted.note(dir) == path);
                if let Some(wanted) = wanted {
                    let have = fs::metadata(wanted.part(dir)).map_or(0, |meta| meta.len());
                    found.push((wanted, have));
                }
            }
            _ => {}
        }
    }
    found
}

/// Move the file `from` into `dir`. On another drive it is copied, and the
/// original only deleted once the copy is complete.
pub fn relocate(from: &Path, dir: &Path, control: &Control) -> Result<End> {
    let name = from.file_name().context("the path has no file name")?;
    let target = dir.join(name);
    ensure!(!target.exists(), "{} already exists", target.display());
    match fs::rename(from, &target) {
        Ok(()) => return Ok(End::Finished),
        Err(err) if err.kind() == ErrorKind::CrossesDevices => {}
        Err(err) => return Err(err).with_context(|| format!("move {}", from.display())),
    }
    copy_over(from, &target, control)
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
    if matches!(copied, Ok(End::Finished)) {
        fs::remove_file(from).with_context(|| {
            format!("It was copied, but {} could not be deleted", from.display())
        })?;
    }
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
            sha256: sum.iter().map(|byte| format!("{byte:02x}")).collect(),
        }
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
        download(wanted, dir, control, open, Duration::ZERO)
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
        assert_eq!(copy_over(&from, &target, &stopped).unwrap(), End::Stopped);
        assert!(from.exists() && !target.exists());

        let end = copy_over(&from, &target, &Control::default());
        assert_eq!(end.unwrap(), End::Finished);
        assert!(!from.exists() && !dir.path().join("new").join(UNFINISHED).exists());
        assert_eq!(fs::read(&target).unwrap(), TEXT);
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
