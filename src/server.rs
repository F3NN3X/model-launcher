//! The one server this app runs: its status, its log and its lifecycle.

use std::{
    collections::VecDeque,
    ops::Range,
    time::{Duration, Instant},
};

use gpui_kit::{
    AppContext as _, Context, FollowMode, ListAlignment, ListState, SharedString, Task, px,
};
use serde::Deserialize;

use crate::{
    engine::Engine,
    launch::Launch,
    process::{Event, Process},
    remote, system,
    usage::{self, Reader, Request},
};

/// ninfer logs its speed every five seconds while it answers.
const SPEED_LIFE: Duration = Duration::from_secs(6);
const LOG_LINES: usize = 5_000;
const POLL: Duration = Duration::from_secs(1);
/// How often to ask a server elsewhere whether it is still there, and how often
/// it may give no answer.
const REMOTE_POLL: Duration = Duration::from_secs(5);
const REMOTE_MISSES: u32 = 3;
/// Closing the engine takes a few seconds; after this it is ended by force.
const STOP_LIMIT: Duration = Duration::from_secs(30);
/// A server that ends by itself again this soon is not started another time.
const STEADY: Duration = Duration::from_secs(600);
/// The log line between a server that ended and the one in its place.
const AGAIN: &str = "[launcher] starting it again";

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Stopped,
    /// Loading the model, with the percentage if the engine reports one.
    Starting(Option<f32>),
    Ready,
    /// Up, with the model unloaded until the next request.
    Asleep,
    Stopping,
    /// It could not start, or ended by itself.
    Failed(SharedString),
}

/// A line of the log.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// When it was printed, as "14:03:22".
    pub at: String,
    pub text: SharedString,
    /// It is from the live window, about a request, and not from the engine.
    pub is_note: bool,
}

/// What to do once the running server is gone.
enum Then {
    Nothing,
    Start(Box<Launch>),
}

struct Running {
    launch: Launch,
    /// None for a server elsewhere, which this app only uses.
    process: Option<Process>,
    /// Questions in a row that such a one did not answer.
    missed: u32,
    then: Then,
    /// It has answered, so its settings work.
    was_ready: bool,
    /// It was started in place of one that ended by itself then.
    after_crash: Option<Instant>,
    _health: Task<()>,
    _stop_limit: Option<Task<()>>,
}

pub struct Server {
    status: Status,
    running: Option<Running>,
    /// Tokens written per second, and when that was measured.
    speed: Option<(f32, Instant)>,
    /// Why the last one ended, once it is started again.
    crash: Option<String>,
    /// Requests that were done since they were last asked for.
    done: Vec<Request>,
    reader: Reader,
    /// When the last of [`Health::requests`] came that is in `done`.
    counted: f64,
    log: VecDeque<Line>,
    /// How many lines there were before those in `log`, since the app started.
    gone: usize,
    /// The log's scroll position; it follows the end until scrolled up.
    log_list: ListState,
}

impl Server {
    pub fn new() -> Self {
        let log_list = ListState::new(0, ListAlignment::Top, px(200.));
        log_list.set_follow_mode(FollowMode::Tail);
        Self {
            status: Status::Stopped,
            running: None,
            speed: None,
            crash: None,
            done: Vec::new(),
            reader: Reader::default(),
            counted: 0.,
            log: VecDeque::new(),
            gone: 0,
            log_list,
        }
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    /// The state in a few words, such as "Running Shockem".
    pub fn headline(&self) -> String {
        let name = self.launch().map_or("", |launch| launch.preset.as_str());
        match &self.status {
            Status::Stopped => "Stopped".into(),
            Status::Starting(_) => format!("Starting {name}"),
            Status::Ready => format!("Running {name}"),
            Status::Asleep => format!("{name} is unloaded"),
            Status::Stopping => format!("Stopping {name}"),
            Status::Failed(_) => "Not running".into(),
        }
    }

    /// The command of the running server.
    pub fn launch(&self) -> Option<&Launch> {
        self.running.as_ref().map(|r| &r.launch)
    }

    /// Tokens written per second, while it answers.
    pub fn speed(&self) -> Option<f32> {
        self.speed.map(|(speed, _)| speed)
    }

    pub fn log(&self) -> &VecDeque<Line> {
        &self.log
    }

    /// The numbers of the lines in the log. A line keeps its own for good.
    pub fn log_span(&self) -> Range<usize> {
        self.gone..self.gone + self.log.len()
    }

    /// Add a line about a request.
    pub fn note(&mut self, text: String, cx: &mut Context<Self>) {
        self.push(text, true);
        cx.notify();
    }

    pub fn log_list(&self) -> &ListState {
        &self.log_list
    }

    /// Show why a start was refused.
    pub fn refuse(&mut self, why: String, cx: &mut Context<Self>) {
        self.status = Status::Failed(why.into());
        cx.notify();
    }

    pub fn take_done(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.done)
    }

    /// Why the server had to be started again; told once.
    pub fn take_crash(&mut self) -> Option<String> {
        self.crash.take()
    }

    pub fn start(&mut self, launch: Launch, cx: &mut Context<Self>) {
        if self.running.is_none() {
            self.clear_log();
            self.spawn(launch, None, cx);
        }
    }

    fn spawn(&mut self, launch: Launch, after_crash: Option<Instant>, cx: &mut Context<Self>) {
        let name = launch.engine.name();
        self.reader = Reader::default();
        self.push_line(launch.command_line());
        let (events, received) = async_channel::unbounded();
        let process = match launch.remote {
            Some(_) => None,
            None => match launch
                .prepare()
                .and_then(|()| Ok(Process::spawn(&launch, events)?))
            {
                Ok(process) => Some(process),
                Err(err) => return self.refuse(format!("{name} could not be started: {err}"), cx),
            },
        };
        cx.spawn(async move |this, cx| {
            while let Ok(event) = received.recv().await {
                // Loading prints many lines at once: draw them together.
                let mut events = vec![event];
                while let Ok(more) = received.try_recv() {
                    events.push(more);
                }
                let handled = this.update(cx, |this, cx| {
                    for event in events {
                        this.on_event(event, cx);
                    }
                    cx.notify();
                });
                if handled.is_err() {
                    return;
                }
            }
        })
        .detach();
        self.status = Status::Starting(None);
        self.running = Some(Running {
            _health: match &launch.remote {
                Some(remote) => watch_remote(launch.url(), remote.key.clone(), cx),
                None => watch_health(launch.url(), launch.engine, cx),
            },
            launch,
            process,
            missed: 0,
            then: Then::Nothing,
            was_ready: false,
            after_crash,
            _stop_limit: None,
        });
        cx.notify();
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.stop_then(Then::Nothing, cx);
    }

    /// Stop the running server and start `launch` in its place.
    pub fn restart(&mut self, launch: Launch, cx: &mut Context<Self>) {
        self.stop_then(Then::Start(launch.into()), cx);
    }

    fn stop_then(&mut self, then: Then, cx: &mut Context<Self>) {
        let Some(running) = &mut self.running else {
            return;
        };
        running.then = then;
        cx.notify();
        let Some(process) = &running.process else {
            // It stays as it is, only unused from now on.
            self.status = Status::Stopping;
            return self.on_exit(None, cx);
        };
        if self.status == Status::Stopping {
            return;
        }
        let loading = matches!(self.status, Status::Starting(_));
        self.status = Status::Stopping;
        // Basalt finishes loading before it notices Ctrl+C (18 s measured), and
        // no engine has work to save yet.
        if loading {
            process.kill();
            return;
        }
        if let Err(err) = process.interrupt() {
            process.kill();
            self.push_line(format!("[launcher] ended by force: {err}"));
            return;
        }
        // Dropped with `running`, so it never reaches a later server.
        running._stop_limit = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STOP_LIMIT).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(process) = this.running.as_ref().and_then(|r| r.process.as_ref()) {
                    process.kill();
                    this.push_line("[launcher] did not stop in time; ended by force".into());
                    cx.notify();
                }
            });
        }));
    }

    fn on_event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Line(line) => {
                if let Some(speed) = ninfer_speed(&line).or_else(|| usage::llama_speed(&line)) {
                    self.speed = Some((speed, Instant::now()));
                }
                self.done.extend(self.reader.read(&line));
                self.push_line(line);
            }
            Event::Exited(code) => self.on_exit(code, cx),
        }
    }

    fn on_exit(&mut self, code: Option<i32>, cx: &mut Context<Self>) {
        let Some(running) = self.running.take() else {
            return;
        };
        self.speed = None;
        if self.status == Status::Stopping {
            self.status = Status::Stopped;
        } else {
            let why = self.exit_reason(running.launch.engine, code, running.was_ready);
            if may_restart(running.was_ready, running.after_crash) {
                self.push_line(format!("[launcher] {why}"));
                self.push_line(AGAIN.into());
                self.crash = Some(why);
                return self.spawn(running.launch, Some(Instant::now()), cx);
            }
            self.status = Status::Failed(why.into());
        }
        match running.then {
            Then::Nothing => {}
            Then::Start(launch) => self.start(*launch, cx),
        }
    }

    /// What a server elsewhere said to being asked for its models.
    fn on_remote(&mut self, answer: Result<(), String>, cx: &mut Context<Self>) {
        let Some(running) = &mut self.running else {
            return;
        };
        let why = match answer {
            Ok(()) => {
                running.missed = 0;
                running.was_ready = true;
                if self.status != Status::Ready {
                    self.status = Status::Ready;
                    cx.notify();
                }
                return;
            }
            Err(why) => why,
        };
        running.missed += 1;
        if !running.was_ready || running.missed >= REMOTE_MISSES {
            self.running = None;
            self.push_line(format!("[launcher] {why}"));
            self.refuse(why, cx);
        }
    }

    /// The engine's own last error if it printed one, else the exit code. One that
    /// has worked may have printed it for a request that has nothing to do with it.
    fn exit_reason(&self, engine: Engine, code: Option<i32>, was_ready: bool) -> String {
        let name = engine.name();
        // Not one from a server before this one.
        let lines = self.log.iter().rev().filter(|line| !line.is_note);
        let own = lines.map(|line| &line.text);
        let own = own.take_while(|line| *line != AGAIN);
        let error = own.into_iter().find_map(|line| {
            let (_, error) = line
                .split_once("error: ")
                .or_else(|| line.split_once(" FATAL "))
                .or_else(|| line.split_once(" ERROR "))
                .or_else(|| line.split_once(" E "))?;
            // llama.cpp's last one only says that it ends.
            Some(error.trim())
                .filter(|error| !error.is_empty() && !error.contains("exiting due to"))
        });
        let code = code.map_or(String::new(), |code| format!(" (exit code {code})"));
        match error {
            Some(error) if was_ready => {
                format!("{name} stopped by itself{code}. Its last error was: {error}")
            }
            Some(error) if error.contains("failed to load draft model") => format!(
                "{name} cannot use this draft model. Get another one, or turn Drafting off under More settings"
            ),
            Some(error) => format!("{name} stopped: {error}"),
            None => format!("{name} stopped by itself{code}"),
        }
    }

    fn on_health(&mut self, health: Option<Health>, cx: &mut Context<Self>) {
        let before = (self.status.clone(), self.speed());
        if let Some(speed) = health.as_ref().and_then(|h| h.speed) {
            self.speed = Some((speed, Instant::now()));
        } else if self.speed.is_some_and(|(_, at)| {
            health.as_ref().is_some_and(|h| h.has_speed) || at.elapsed() > SPEED_LIFE
        }) {
            self.speed = None;
        }
        if let Some(health) = health {
            for (at, request) in &health.requests {
                if *at > self.counted {
                    self.counted = *at;
                    self.done.push(*request);
                    cx.notify();
                }
            }
            self.status = next_status(&self.status, &health);
            if let Some(running) = &mut self.running {
                running.was_ready |= self.status == Status::Ready;
            }
        }
        if before != (self.status.clone(), self.speed()) {
            cx.notify();
        }
    }

    fn clear_log(&mut self) {
        self.gone += self.log.len();
        self.log.clear();
        self.log_list.reset(0);
        self.log_list.set_follow_mode(FollowMode::Tail);
    }

    fn push_line(&mut self, line: String) {
        self.push(line, false);
    }

    fn push(&mut self, text: String, is_note: bool) {
        if self.log.len() == LOG_LINES {
            self.log.pop_front();
            self.gone += 1;
            self.log_list.splice(0..1, 0);
        }
        let end = self.log.len();
        self.log.push_back(Line {
            at: system::local_time(),
            text: text.into(),
            is_note,
        });
        self.log_list.splice(end..end, 1);
    }
}

/// Whether a server that ended by itself is started again: only one that has
/// worked, and not over and over.
fn may_restart(was_ready: bool, after_crash: Option<Instant>) -> bool {
    was_ready && after_crash.is_none_or(|at| at.elapsed() > STEADY)
}

/// Where a server that answered with `health` stands.
fn next_status(status: &Status, health: &Health) -> Status {
    match status {
        // Basalt answers before the model is in.
        Status::Starting(_) | Status::Ready | Status::Asleep if health.loaded => Status::Ready,
        Status::Starting(_) => Status::Starting(health.percent),
        // It was unloaded, and the next request loads it again.
        Status::Ready | Status::Asleep if health.loading => Status::Starting(health.percent),
        Status::Ready | Status::Asleep => Status::Asleep,
        Status::Stopped | Status::Stopping | Status::Failed(_) => status.clone(),
    }
}

/// The parts used of a `GET /health` answer. ninfer only answers once the model
/// is in, and says nothing about it.
#[derive(Debug, PartialEq, Deserialize)]
struct Health {
    #[serde(default = "yes")]
    loaded: bool,
    #[serde(default)]
    loading: bool,
    percent: Option<f32>,
    /// Tokens per second now, from the `GET /metrics` of Basalt and Strata.
    #[serde(skip)]
    speed: Option<f32>,
    /// Whether `speed` was asked for, so that `None` means idle.
    #[serde(skip)]
    has_speed: bool,
    /// The last requests, with when each came, where the log does not tell.
    #[serde(skip)]
    requests: Vec<(f64, Request)>,
}

fn yes() -> bool {
    true
}

/// Basalt's speed, while it writes.
fn basalt_speed(metrics: &str) -> Option<f32> {
    let metrics: serde_json::Value = serde_json::from_str(metrics).ok()?;
    let live = &metrics["live"];
    (live["state"] == "generating")
        .then(|| live["tok_s"].as_f64())?
        .map(|speed| speed as f32)
}

/// The last requests in Strata's answer, the oldest first.
fn strata_requests(metrics: &str) -> Vec<(f64, Request)> {
    let metrics: serde_json::Value = serde_json::from_str(metrics).unwrap_or_default();
    let requests = metrics["requests"].as_array();
    let read = |request: &serde_json::Value| {
        let done = Request {
            prompt: request["prompt_tokens"].as_u64()?,
            cached: request["reused"].as_u64().unwrap_or(0),
            written: request["output_tokens"].as_u64()?,
            speed: request["decode_tok_s"].as_f64(),
        };
        Some((request["time"].as_f64()?, done))
    };
    let mut found: Vec<_> = requests.into_iter().flatten().filter_map(read).collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found
}

/// The speed in ninfer's `throughput | 5.0s | decode 150.5 tok/s (754 tok) | …`.
fn ninfer_speed(line: &str) -> Option<f32> {
    let (_, rates) = line.split_once(" throughput | ")?;
    let (_, decode) = rates.split_once("decode ")?;
    decode.split_once(" tok/s")?.0.replace(',', "").parse().ok()
}

fn ask_health(agent: &ureq::Agent, url: &str, engine: Engine) -> Option<Health> {
    let get = |path: &str| {
        let mut answer = agent.get(format!("{url}{path}")).call().ok()?;
        answer.body_mut().read_to_string().ok()
    };
    let health: Health = serde_json::from_str(&get("/health")?).ok()?;
    if !matches!(engine, Engine::Basalt | Engine::Relic | Engine::Strata) || !health.loaded {
        return Some(health);
    }
    let metrics = get("/metrics").unwrap_or_default();
    Some(Health {
        speed: basalt_speed(&metrics),
        has_speed: true,
        requests: match engine {
            Engine::Relic | Engine::Strata => strata_requests(&metrics),
            _ => Vec::new(),
        },
        ..health
    })
}

fn watch_health(url: String, engine: Engine, cx: &mut Context<Server>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(3)))
            .build()
            .into();
        loop {
            cx.background_executor().timer(POLL).await;
            let (agent, url) = (agent.clone(), url.clone());
            let health = cx
                .background_spawn(async move { ask_health(&agent, &url, engine) })
                .await;
            if this
                .update(cx, |this, cx| this.on_health(health, cx))
                .is_err()
            {
                return;
            }
        }
    })
}

fn watch_remote(address: String, key: Option<String>, cx: &mut Context<Server>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            let (address, key) = (address.clone(), key.clone());
            let answer = cx
                .background_spawn(async move {
                    let models = remote::models(&address, key.as_deref());
                    models.map(|_| ()).map_err(|err| format!("{err:#}"))
                })
                .await;
            if this
                .update(cx, |this, cx| this.on_remote(answer, cx))
                .is_err()
            {
                return;
            }
            cx.background_executor().timer(REMOTE_POLL).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn health(json: &str) -> Health {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn a_basalt_server_loads_sleeps_and_wakes() {
        let loading = health(r#"{"loaded":false,"loading":true,"percent":42,"swap":null}"#);
        let loaded = health(r#"{"loaded":true,"loading":false,"percent":null}"#);
        let unloaded = health(r#"{"loaded":false,"loading":false,"percent":null}"#);

        let starting = next_status(&Status::Starting(None), &loading);
        assert_eq!(starting, Status::Starting(Some(42.)));
        // not asleep before it was ever ready.
        let early = next_status(&Status::Starting(None), &unloaded);
        assert_eq!(early, Status::Starting(None));
        let ready = next_status(&starting, &loaded);
        assert_eq!(ready, Status::Ready);
        let asleep = next_status(&ready, &unloaded);
        assert_eq!(asleep, Status::Asleep);
        assert_eq!(next_status(&asleep, &unloaded), Status::Asleep);
        assert_eq!(next_status(&asleep, &loading), Status::Starting(Some(42.)));
        assert_eq!(next_status(&Status::Stopping, &loaded), Status::Stopping);
    }

    #[test]
    fn ninfer_is_ready_once_it_answers() {
        let answer = health(r#"{"status":"ok"}"#);
        assert_eq!(next_status(&Status::Starting(None), &answer), Status::Ready);
    }

    #[test]
    fn speed_is_read_from_both_engines() {
        let line = "2026-12-21 23:27:43.037  INFO  throughput | 5.0s | prefill 12.8 tok/s (64 tok) | decode 1,130.8 tok/s (654 tok) | running 1";
        assert_eq!(ninfer_speed(line), Some(1130.8));
        assert_eq!(ninfer_speed("req#1 done | decode 140.4 tok/s"), None);
        let busy = r#"{"live":{"state":"generating","tok_s":713.0}}"#;
        assert_eq!(basalt_speed(busy), Some(713.));
        let idle = r#"{"live":{"state":"idle","tok_s":713.0}}"#;
        assert_eq!(basalt_speed(idle), None);
        let metrics = r#"{"requests":[{"time":5.5,"prompt_tokens":40,"reused":8,"output_tokens":600,"decode_tok_s":126.8}]}"#;
        let request = Request {
            prompt: 40,
            cached: 8,
            written: 600,
            speed: Some(126.8),
        };
        assert_eq!(strata_requests(metrics), [(5.5, request)]);
        assert!(strata_requests("").is_empty());
    }

    #[test]
    fn a_failure_quotes_the_engines_error() {
        let mut server = Server::new();
        let reason = |server: &Server, engine| server.exit_reason(engine, Some(2), false);
        assert!(reason(&server, Engine::Basalt).contains("exit code 2"));
        server.push_line("[server] error: not enough VRAM".into());
        server.push_line("[server] stopped".into());
        assert_eq!(
            reason(&server, Engine::Basalt),
            "Basalt stopped: not enough VRAM"
        );
        server.push_line("0.02 E srv load_model: failed to load draft model, 'd.gguf'".into());
        assert!(reason(&server, Engine::LlamaCpp).contains("Drafting off"));
        server.push_line("2026-12-21 23:27:43.037  ERROR startup failed".into());
        server.push_line("2026-12-21 23:27:43.137  FATAL out of memory".into());
        assert_eq!(
            reason(&server, Engine::Ninfer),
            "ninfer stopped: out of memory"
        );
    }

    #[test]
    fn only_a_server_that_worked_is_started_again_and_once() {
        assert!(may_restart(true, None));
        assert!(!may_restart(false, None));
        assert!(!may_restart(true, Some(Instant::now())));
        let mut server = Server::new();
        server.push_line("[server] error: the old one".into());
        server.push_line(AGAIN.into());
        let reason = server.exit_reason(Engine::Basalt, Some(2), true);
        assert_eq!(reason, "Basalt stopped by itself (exit code 2)");
        server.push_line("[server] error: one request".into());
        let reason = server.exit_reason(Engine::Basalt, Some(2), true);
        assert!(reason.contains("exit code 2") && reason.ends_with("was: one request"));
    }

    #[test]
    fn the_log_keeps_the_newest_lines() {
        let mut server = Server::new();
        for n in 0..LOG_LINES + 2 {
            server.push_line(n.to_string());
        }
        assert_eq!(server.log.len(), LOG_LINES);
        assert_eq!(server.log[0].text, "2");
        assert_eq!(server.log_span(), 2..LOG_LINES + 2);
        assert_eq!(server.log_list.item_count(), LOG_LINES);
    }
}
