//! The downloads and moves under way, each on a thread of its own.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering::Relaxed},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};
use gpui_kit::{Context, EventEmitter, Task};

use crate::{
    config::Config,
    engine::Engine,
    engines, hub, launch, packs,
    strata::{self, Model},
    system,
    transfer::{self, Control, End, Permanent, Wanted},
};

const POLL: Duration = Duration::from_millis(500);
/// Before the first new try after a dropped connection; later ones wait longer.
const PAUSE: Duration = Duration::from_millis(500);
/// Left free on the drive, as Windows does badly without any.
pub const SPARE_BYTES: u64 = 1 << 30;

#[derive(Clone, Debug, PartialEq)]
pub enum Work {
    Download(Wanted),
    /// A model that the Strata in a folder loads itself.
    Fetch {
        model: Box<Model>,
        strata: PathBuf,
    },
    /// The file to move.
    Move(PathBuf),
    /// A version of an engine to install.
    Install {
        version: String,
        archive: Wanted,
        more: Option<Wanted>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// For its turn. Moves go one at a time, as disks are slower at two, and
    /// downloads as many as the user allows.
    Waiting,
    Running,
    /// Told to stop, which takes effect with the next bytes.
    Stopping,
    Paused,
    Failed(String),
}

pub struct Job {
    pub id: usize,
    pub engine: Engine,
    pub work: Work,
    /// Where the file goes.
    pub dir: PathBuf,
    pub file: String,
    pub bytes: u64,
    pub state: State,
    /// Bytes per second.
    pub speed: Option<f64>,
    control: Arc<Control>,
    _watch: Option<Task<()>>,
}

impl Job {
    pub fn done(&self) -> u64 {
        self.control.before.load(Relaxed) + self.control.done.load(Relaxed)
    }

    pub fn is_checking(&self) -> bool {
        self.control.checking.load(Relaxed)
    }

    pub fn is_setting_up(&self) -> bool {
        self.control.setting_up.load(Relaxed)
    }

    /// What Strata says it is doing.
    pub fn note(&self) -> String {
        self.control.note()
    }

    /// Whether it loads a model, of which only some go at the same time.
    pub fn is_download(&self) -> bool {
        matches!(self.work, Work::Download(_) | Work::Fetch { .. })
    }

    pub fn is_active(&self) -> bool {
        matches!(self.state, State::Running | State::Stopping)
    }

    /// The seconds left at the present speed.
    pub fn seconds_left(&self) -> Option<u64> {
        let speed = self.speed.filter(|speed| *speed > 0.)?;
        Some((self.bytes.saturating_sub(self.done()) as f64 / speed) as u64)
    }
}

/// A file is complete and in its place.
pub struct Finished {
    pub engine: Engine,
    pub work: Work,
    pub file: String,
    pub dir: PathBuf,
}

pub struct Jobs {
    jobs: Vec<Job>,
    next_id: usize,
    /// Downloads at the same time.
    at_once: usize,
}

impl EventEmitter<Finished> for Jobs {}

impl Jobs {
    /// With the downloads the last run did not finish, paused.
    pub fn new(config: &Config) -> Self {
        let mut jobs = Self {
            jobs: Vec::new(),
            next_id: 0,
            at_once: config.downloads_at_once.0,
        };
        for engine in Engine::ALL {
            for dir in config.model_dirs(engine) {
                for (wanted, have) in transfer::unfinished(&dir) {
                    let ix = jobs.add(engine, dir.clone(), Work::Download(wanted));
                    jobs.jobs[ix].control.done.store(have, Relaxed);
                }
            }
        }
        jobs
    }

    pub fn all(&self) -> &[Job] {
        &self.jobs
    }

    /// Whether the file at `path` is being moved away, or about to be.
    pub fn is_moving(&self, path: &Path) -> bool {
        self.jobs.iter().any(|job| {
            (job.is_active() || job.state == State::Waiting)
                && matches!(&job.work, Work::Move(from) if from == path)
        })
    }

    /// Whether a version of `engine` is being installed, or could be resumed.
    pub fn installs(&self, engine: Engine) -> bool {
        let mut jobs = self.jobs.iter();
        jobs.any(|job| job.engine == engine && matches!(job.work, Work::Install { .. }))
    }

    pub fn download_of(&self, wanted: &Wanted) -> Option<&Job> {
        self.jobs
            .iter()
            .find(|job| matches!(&job.work, Work::Download(w) if w.sha256 == wanted.sha256))
    }

    /// The one that loads Strata's model with its settings in `file`.
    pub fn fetch_of(&self, file: &str) -> Option<&Job> {
        self.jobs
            .iter()
            .find(|job| matches!(&job.work, Work::Fetch { model, .. } if model.file == file))
    }

    fn add(&mut self, engine: Engine, dir: PathBuf, work: Work) -> usize {
        let (file, bytes) = match &work {
            Work::Download(wanted) => (wanted.file.clone(), wanted.size()),
            Work::Fetch { model, .. } => (model.file.clone(), model.bytes()),
            Work::Install {
                version,
                archive,
                more,
            } => (
                format!("{} {version}", engine.name()),
                archive.bytes + more.as_ref().map_or(0, |more| more.bytes),
            ),
            Work::Move(from) => (
                from.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into(),
                packs::size_of(from),
            ),
        };
        self.jobs.push(Job {
            id: self.next_id,
            engine,
            work,
            dir,
            file,
            bytes,
            state: State::Paused,
            speed: None,
            control: Arc::default(),
            _watch: None,
        });
        self.next_id += 1;
        self.jobs.len() - 1
    }

    pub fn start(&mut self, engine: Engine, dir: PathBuf, work: Work, cx: &mut Context<Self>) {
        let ix = self.add(engine, dir, work);
        self.run_or_wait(ix, cx);
    }

    fn run_or_wait(&mut self, ix: usize, cx: &mut Context<Self>) {
        if !self.has_turn(ix) {
            self.jobs[ix].state = State::Waiting;
            cx.notify();
        } else {
            self.run(ix, cx);
        }
    }

    fn has_turn(&self, ix: usize) -> bool {
        let wanted = &self.jobs[ix];
        let active = |same: fn(&Job) -> bool| {
            let jobs = self.jobs.iter();
            jobs.filter(|job| job.is_active() && same(job)).count()
        };
        match wanted.work {
            // Strata's share files, such as its engine, so one at a time.
            Work::Fetch { .. } if active(|job| matches!(job.work, Work::Fetch { .. })) > 0 => false,
            Work::Fetch { .. } | Work::Download(_) => active(Job::is_download) < self.at_once,
            Work::Move(_) => active(|job| matches!(job.work, Work::Move(_))) < 1,
            Work::Install { .. } => true,
        }
    }

    fn run_waiting(&mut self, cx: &mut Context<Self>) {
        let next = |this: &Self| {
            (0..this.jobs.len())
                .find(|ix| this.jobs[*ix].state == State::Waiting && this.has_turn(*ix))
        };
        while let Some(ix) = next(self) {
            self.run(ix, cx);
        }
    }

    pub fn set_at_once(&mut self, at_once: usize, cx: &mut Context<Self>) {
        self.at_once = at_once;
        self.run_waiting(cx);
    }

    /// Whether another one that waits comes before it.
    pub fn is_behind(&self, id: usize) -> bool {
        let waiting = |job: &&Job| job.state == State::Waiting && job.is_download();
        self.jobs
            .iter()
            .find(waiting)
            .is_some_and(|job| job.id != id)
    }

    /// Let a download that waits go before the others that do.
    pub fn put_first(&mut self, id: usize, cx: &mut Context<Self>) {
        let first = self.jobs.iter().position(|j| j.state == State::Waiting);
        if let (Some(ix), Some(first)) = (self.position(id), first)
            && first < ix
            && self.jobs[ix].state == State::Waiting
        {
            let job = self.jobs.remove(ix);
            self.jobs.insert(first, job);
            cx.notify();
        }
    }

    pub fn resume(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(ix) = self.position(id).filter(|ix| !self.jobs[*ix].is_active()) {
            self.run_or_wait(ix, cx);
        }
    }

    /// Pause a download, or give up a move.
    pub fn stop(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(ix) = self.position(id) {
            let job = &mut self.jobs[ix];
            if job.state == State::Waiting {
                job.state = State::Paused;
                cx.notify();
            } else if job.state == State::Running {
                job.control.stop.store(true, Relaxed);
                job.state = State::Stopping;
                cx.notify();
            }
        }
    }

    /// Take a job that is not running off the list, with what it has loaded.
    pub fn discard(&mut self, id: usize, cx: &mut Context<Self>) -> Result<()> {
        let Some(ix) = self.position(id).filter(|ix| !self.jobs[*ix].is_active()) else {
            return Ok(());
        };
        let job = &self.jobs[ix];
        match &job.work {
            Work::Download(wanted) => transfer::discard(wanted, &job.dir)?,
            Work::Fetch { model, .. } => strata::discard(model, &job.dir)?,
            Work::Install { archive, more, .. } => {
                for wanted in std::iter::once(archive).chain(more) {
                    transfer::discard(wanted, &job.dir)?;
                    transfer::remove(&job.dir.join(&wanted.file))?;
                }
            }
            Work::Move(_) => {}
        }
        self.jobs.remove(ix);
        cx.notify();
        Ok(())
    }

    fn position(&self, id: usize) -> Option<usize> {
        self.jobs.iter().position(|job| job.id == id)
    }

    fn run(&mut self, ix: usize, cx: &mut Context<Self>) {
        let job = &mut self.jobs[ix];
        let id = job.id;
        let control = Arc::new(Control::default());
        control.done.store(job.done(), Relaxed);
        job.control = control.clone();
        job.state = State::Running;
        job.speed = None;

        let (ended, end) = async_channel::bounded(1);
        let (engine, dir, work, bytes) = (job.engine, job.dir.clone(), job.work.clone(), job.bytes);
        thread::spawn(move || {
            let _ = ended.send_blocking(carry_out(engine, &dir, &work, bytes, &control));
        });
        cx.spawn(async move |this, cx| {
            // A closed channel means the thread broke down.
            let end = end
                .recv()
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!("It ended unexpectedly")));
            let _ = this.update(cx, |this, cx| this.on_end(id, end, cx));
        })
        .detach();
        job._watch = Some(cx.spawn(async move |this, cx| {
            let mut last = None;
            loop {
                cx.background_executor().timer(POLL).await;
                let updated = this.update(cx, |this, cx| {
                    if let Some(ix) = this.position(id) {
                        last = Some(this.jobs[ix].measure(last));
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    return;
                }
            }
        }));
        cx.notify();
    }

    fn on_end(&mut self, id: usize, end: Result<End>, cx: &mut Context<Self>) {
        let Some(ix) = self.position(id) else { return };
        let job = &mut self.jobs[ix];
        job._watch = None;
        job.speed = None;
        job.control.checking.store(false, Relaxed);
        job.control.setting_up.store(false, Relaxed);
        match (end, &job.work) {
            (Ok(End::Finished), _) => {
                let job = self.jobs.remove(ix);
                cx.emit(Finished {
                    engine: job.engine,
                    work: job.work,
                    file: job.file,
                    dir: job.dir,
                });
            }
            (Ok(End::Stopped), Work::Download(_) | Work::Fetch { .. } | Work::Install { .. }) => {
                job.state = State::Paused
            }
            (Ok(End::Stopped), Work::Move(_)) => {
                self.jobs.remove(ix);
            }
            (Err(err), _) => job.state = State::Failed(format!("{err:#}")),
        }
        self.run_waiting(cx);
        cx.notify();
    }
}

impl Job {
    /// Update the speed from the bytes since `last`, smoothed.
    fn measure(&mut self, last: Option<(Instant, u64)>) -> (Instant, u64) {
        let now = (Instant::now(), self.done());
        if let Some((then, had)) = last {
            let seconds = (now.0 - then).as_secs_f64();
            let speed = now.1.saturating_sub(had) as f64 / seconds;
            self.speed = Some(self.speed.map_or(speed, |was| was * 0.8 + speed * 0.2));
        }
        now
    }
}

fn carry_out(
    engine: Engine,
    dir: &Path,
    work: &Work,
    bytes: u64,
    control: &Control,
) -> Result<End> {
    let has_room = |bytes: u64| -> Result<()> {
        let needed = bytes.saturating_sub(control.done.load(Relaxed)) + SPARE_BYTES;
        std::fs::create_dir_all(dir)?;
        if let Some(free) = system::free_disk_bytes(dir) {
            ensure!(
                free >= needed,
                "{} has {} free, and this needs {}",
                dir.display(),
                gib(free),
                gib(needed)
            );
        }
        Ok(())
    };
    match work {
        Work::Install {
            version,
            archive,
            more,
        } => {
            // The archive, and what is in it.
            has_room(bytes * 5)?;
            engines::install(engine, version, archive, more.as_ref(), control, PAUSE)
        }
        Work::Download(wanted) => {
            has_room(bytes)?;
            if control.done.load(Relaxed) == 0 {
                check_format(engine, wanted)?;
            }
            transfer::download(wanted, dir, control, hub::open, PAUSE)
        }
        Work::Fetch { model, strata } => {
            has_room(bytes)?;
            strata::fetch(strata, model, dir, control)
        }
        Work::Move(from) => {
            std::fs::create_dir_all(dir)?;
            if !system::same_drive(from, dir) {
                has_room(bytes)?;
            }
            transfer::relocate(from, dir, control)
        }
    }
}

/// Find out that the engine cannot load it before 30 GB are here.
fn check_format(engine: Engine, wanted: &Wanted) -> Result<()> {
    let mut head = [0; launch::HEAD];
    hub::open(wanted, 0)?.read_exact(&mut head)?;
    if !launch::loads(engine, &head) {
        let why = format!("{} {}", wanted.file, launch::wrong_version(engine));
        return Err(Permanent(why).into());
    }
    Ok(())
}

pub fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / (1u64 << 30) as f64)
}
