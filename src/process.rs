//! The server's process: its output, a clean stop, and no strays.
//!
//! `basalt.exe` starts a Python server, which starts the engine. All of them
//! run in one job object that Windows ends with this app, so a crash here
//! never leaves 25 GB of video memory held by a server nobody can see.

use std::{
    io::{self, BufRead as _, BufReader, Read},
    os::windows::{
        io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
        process::CommandExt as _,
    },
    process::{Child, Command, Stdio},
    ptr,
    sync::Arc,
    thread,
    time::Duration,
};

use async_channel::Sender;
use windows_sys::Win32::System::{
    Console::{
        AttachConsole, CTRL_C_EVENT, FreeConsole, GenerateConsoleCtrlEvent, SetConsoleCtrlHandler,
    },
    JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject,
    },
    Threading::{CREATE_NO_WINDOW, DETACHED_PROCESS},
};

use crate::launch::Launch;

/// `model-launcher --interrupt <pid> <times>`: press Ctrl+C in that process's
/// console.
pub const INTERRUPT: &str = "--interrupt";

/// NInfer-all wants the second press within five seconds of the first.
const BETWEEN_INTERRUPTS: Duration = Duration::from_millis(700);

/// How often [`run`] looks whether it is over.
const BETWEEN_LOOKS: Duration = Duration::from_millis(100);

pub enum Event {
    Line(String),
    /// Sent last, once every process of the server is gone.
    Exited(Option<i32>),
}

pub struct Process {
    pid: u32,
    interrupts: u32,
    job: Arc<Job>,
}

impl Process {
    pub fn spawn(launch: &Launch, events: Sender<Event>) -> io::Result<Self> {
        // A launcher started with Ctrl+C ignored would pass that on, and the
        // server could then not be asked to stop.
        // SAFETY: a null handler only sets this process's ignore flag.
        unsafe { SetConsoleCtrlHandler(None, 0) };
        let job = Arc::new(Job::new()?);
        let mut child = Command::new(&launch.exe)
            .args(&launch.args)
            .current_dir(&launch.dir)
            .env("PYTHONUNBUFFERED", "1")
            .env("PYTHONIOENCODING", "utf-8")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // a console of its own, without a window, for Ctrl+C to reach.
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        if let Err(err) = job.add(&child) {
            let _ = child.kill();
            return Err(err);
        }
        let process = Self {
            pid: child.id(),
            interrupts: launch.engine.interrupts(),
            job: job.clone(),
        };
        let readers = [
            child.stdout.take().map(|out| read_lines(out, &events)),
            child.stderr.take().map(|err| read_lines(err, &events)),
        ];
        thread::spawn(move || {
            let code = child.wait().ok().and_then(|status| status.code());
            // Nothing outlives the first process; this also closes the pipes the
            // readers wait on.
            job.kill();
            for reader in readers.into_iter().flatten() {
                let _ = reader.join();
            }
            let _ = events.send_blocking(Event::Exited(code));
        });
        Ok(process)
    }

    /// Ask the server to stop, as Ctrl+C in its window would: it finishes its
    /// token totals and closes the engine.
    pub fn interrupt(&self) -> io::Result<()> {
        // A console can only be signalled from inside, and entering it here
        // would aim the Ctrl+C at this app too. A helper does it instead.
        Command::new(std::env::current_exe()?)
            .args([
                INTERRUPT,
                &self.pid.to_string(),
                &self.interrupts.to_string(),
            ])
            .creation_flags(DETACHED_PROCESS)
            .spawn()
            .map(drop)
    }

    pub fn kill(&self) {
        self.job.kill();
    }
}

/// How something that [`run`] ran came to its end.
pub enum Ended {
    Stopped,
    Exited {
        code: Option<i32>,
        /// What it wrote as errors.
        errors: Vec<String>,
    },
}

/// Run `command` to its end, with all it starts, and pass on what it writes. It
/// is ended when `stop` says so, or with this app.
pub fn run(
    mut command: Command,
    stop: impl Fn() -> bool,
    mut on_line: impl FnMut(&str),
) -> io::Result<Ended> {
    let job = Job::new()?;
    let mut child = command
        .env("PYTHONUNBUFFERED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    if let Err(err) = job.add(&child) {
        let _ = child.kill();
        return Err(err);
    }
    let (lines, written) = async_channel::unbounded();
    let (failures, errors) = async_channel::unbounded();
    let readers = [
        child.stdout.take().map(|out| read_lines(out, &lines)),
        child.stderr.take().map(|err| read_lines(err, &failures)),
    ];
    let mut pass_on = || {
        while let Ok(Event::Line(line)) = written.try_recv() {
            on_line(&line);
        }
    };
    let code = loop {
        pass_on();
        if let Some(status) = child.try_wait()? {
            break status.code();
        }
        if stop() {
            job.kill();
            child.wait()?;
            return Ok(Ended::Stopped);
        }
        thread::sleep(BETWEEN_LOOKS);
    };
    // Closes the pipes that the readers wait on.
    job.kill();
    for reader in readers.into_iter().flatten() {
        let _ = reader.join();
    }
    pass_on();
    let mut said = Vec::new();
    while let Ok(Event::Line(line)) = errors.try_recv() {
        said.push(line);
    }
    Ok(Ended::Exited { code, errors: said })
}

/// The helper's whole life; returns its exit code.
pub fn send_interrupt(pid: u32, times: u32) -> i32 {
    // SAFETY: plain calls without pointers. Ctrl+C is ignored here first, so
    // the helper does not end itself before the others get it.
    unsafe {
        FreeConsole();
        if AttachConsole(pid) == 0 || SetConsoleCtrlHandler(None, 1) == 0 {
            return 1;
        }
        for press in 0..times {
            if press > 0 {
                thread::sleep(BETWEEN_INTERRUPTS);
            }
            if GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0) == 0 {
                return 1;
            }
        }
        0
    }
}

fn read_lines(
    stream: impl Read + Send + 'static,
    events: &Sender<Event>,
) -> thread::JoinHandle<()> {
    let events = events.clone();
    thread::spawn(move || {
        let mut stream = BufReader::new(stream);
        let mut bytes = Vec::new();
        while stream.read_until(b'\n', &mut bytes).is_ok_and(|n| n > 0) {
            let line = shown_line(&bytes);
            if events.send_blocking(Event::Line(line)).is_err() {
                return;
            }
            bytes.clear();
        }
    })
}

/// The line as a console would leave it: a progress line that redraws itself
/// with carriage returns shows only its last state.
fn shown_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_end();
    text.rsplit('\r').next().unwrap_or(text).to_string()
}

/// A job object that ends its processes when its last handle closes.
struct Job(OwnedHandle);

impl Job {
    fn new() -> io::Result<Self> {
        // SAFETY: the handle is checked before it is owned, and `limits` is
        // the struct this information class takes.
        unsafe {
            let handle = CreateJobObjectW(ptr::null(), ptr::null());
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Self(OwnedHandle::from_raw_handle(handle));
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            check(SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                ptr::from_ref(&limits).cast(),
                size_of_val(&limits) as u32,
            ))?;
            Ok(job)
        }
    }

    fn add(&self, child: &Child) -> io::Result<()> {
        // SAFETY: both handles are open for the length of the call.
        check(unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), child.as_raw_handle()) })
    }

    fn kill(&self) {
        // SAFETY: the handle is open. An empty job is fine.
        unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
    }
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{apps::LocalModel, engine::Engine};

    fn cmd(script: &str) -> Launch {
        Launch {
            preset: String::new(),
            engine: Engine::Basalt,
            exe: "cmd.exe".into(),
            dir: std::env::temp_dir(),
            args: vec!["/d".into(), "/c".into(), script.into()],
            port: 0,
            public_port: 0,
            model: LocalModel {
                id: String::new(),
                port: 0,
                context: 0,
                vision: false,
                embeds: false,
            },
            remote: None,
        }
    }

    /// Everything a run sends, or a panic if it never ends.
    fn finish(events: async_channel::Receiver<Event>) -> (Vec<String>, Option<i32>) {
        let (done, wait) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let mut lines = Vec::new();
            while let Ok(event) = events.recv_blocking() {
                match event {
                    Event::Line(line) => lines.push(line),
                    Event::Exited(code) => {
                        let _ = done.send((lines, code));
                        return;
                    }
                }
            }
        });
        wait.recv_timeout(Duration::from_secs(20))
            .expect("the process should end")
    }

    #[test]
    fn output_and_exit_code_arrive_in_order() {
        let (tx, rx) = async_channel::unbounded();
        let _process = Process::spawn(&cmd("echo one&echo two&exit 3"), tx).unwrap();
        let (lines, code) = finish(rx);
        assert_eq!(lines, ["one", "two"]);
        assert_eq!(code, Some(3));
    }

    #[test]
    fn kill_ends_the_whole_tree() {
        let (tx, rx) = async_channel::unbounded();
        // the inner ping holds the output pipe, so this only ends if it dies.
        let process = Process::spawn(&cmd("cmd /c ping -n 60 127.0.0.1"), tx).unwrap();
        thread::sleep(Duration::from_millis(300));
        process.kill();
        assert_eq!(finish(rx).1, Some(1));
    }

    #[test]
    fn a_redrawn_line_shows_its_last_state() {
        assert_eq!(shown_line(b"10%\r50%\r100%\r\n"), "100%");
        assert_eq!(shown_line(b"plain\r\n"), "plain");
        assert_eq!(shown_line(b"\n"), "");
    }
}
