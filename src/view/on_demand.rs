//! Starting the server when an app asks for the model, and stopping it when
//! nobody does. And counting what it did meanwhile.

use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

use async_channel::Sender;
use gpui_kit::component::{select::Select, switch::Switch};
use gpui_kit::{
    AnyElement, Context, Entity, ParentElement as _, SharedString, Styled as _, Window, div, px,
};

use super::Launcher;
use crate::{
    config::Config,
    door::{Door, Route, To},
    engine::Engine,
    live::Live,
    preset::Preset,
    server::{Server, Status},
    system, ui, usage,
    watch::Watch,
};

const POLL: Duration = Duration::from_secs(5);
/// How often a request that waits for room looks again.
const ROOM_POLL: Duration = Duration::from_secs(2);
/// How long nobody has used a model before it makes room for another.
const UNUSED: Duration = Duration::from_secs(5);
/// An engine can be silent for this long while it reads a very long prompt.
const SILENT: Duration = Duration::from_secs(300);
/// Until the figure for the video memory is a new one.
const MEASURED: Duration = Duration::from_secs(4);

enum State {
    Closed,
    Open(Door),
    Failed(SharedString),
}

pub(super) struct OnDemand {
    state: State,
    wakes: Sender<String>,
    pub watch: Arc<Watch>,
    pub live: Arc<Live>,
    /// The models that the user stopped, so requests do not start them.
    pub held: HashSet<String>,
    /// Those that wait until others have made room for them.
    waiting: HashSet<String>,
    /// When a server last ended.
    freed: Option<Instant>,
}

impl OnDemand {
    pub fn new(window: &mut Window, cx: &mut Context<Launcher>) -> Self {
        let (wakes, woken) = async_channel::unbounded::<String>();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(id) = woken.recv().await {
                // Several requests may wait for the same start.
                let mut ids = HashSet::from([id]);
                while let Ok(id) = woken.try_recv() {
                    ids.insert(id);
                }
                let woke = this.update_in(cx, |this, window, cx| {
                    for id in ids {
                        this.on_wake(&id, window, cx);
                    }
                });
                if woke.is_err() {
                    return;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(ROOM_POLL).await;
                let looked = this.update_in(cx, |this, window, cx| {
                    for id in std::mem::take(&mut this.on_demand.waiting) {
                        let is_awaited = match &this.on_demand.state {
                            State::Open(door) => door.is_awaited(&id),
                            _ => false,
                        };
                        if is_awaited {
                            this.on_wake(&id, window, cx);
                        }
                    }
                });
                if looked.is_err() {
                    return;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                let looked = this.update(cx, |this, cx| {
                    this.stop_if_quiet(cx);
                    this.keep_awake(cx);
                });
                if looked.is_err() {
                    return;
                }
            }
        })
        .detach();
        Self {
            state: State::Closed,
            wakes,
            watch: Arc::default(),
            live: Arc::default(),
            held: HashSet::new(),
            waiting: HashSet::new(),
            freed: None,
        }
    }

    /// The port that this app holds for it.
    pub fn port(&self) -> Option<u16> {
        match &self.state {
            State::Open(door) => Some(door.port()),
            _ => None,
        }
    }

    /// Whether a request would start the model.
    pub fn waits_for(&self, id: &str) -> bool {
        matches!(self.state, State::Open(_)) && !self.held.contains(id)
    }

    /// Why the port for apps is not open.
    pub fn problem(&self) -> Option<&SharedString> {
        match &self.state {
            State::Failed(why) => Some(why),
            _ => None,
        }
    }

    pub fn memory_freed(&mut self) {
        self.freed = Some(Instant::now());
    }
}

impl Launcher {
    /// Open or close the port that apps ask at, and lead it to the servers.
    pub(super) fn sync_on_demand(&mut self, cx: &mut Context<Self>) {
        let running = self.servers.running(cx);
        let port = running.first().map(|(_, launch)| launch.public_port);
        let Some(port) = port.or(self.config.on_demand.then_some(self.config.port)) else {
            self.on_demand.state = State::Closed;
            return;
        };
        if self.on_demand.port() != Some(port) {
            // Closed first, as it may hold what the next one needs.
            self.on_demand.state = State::Closed;
            self.on_demand.state = match Door::open(port, self.on_demand.wakes.clone()) {
                Ok(door) => {
                    door.show_to(&self.on_demand.watch, &self.on_demand.live);
                    State::Open(door)
                }
                Err(err) => State::Failed(format!("Port {port} could not be opened: {err}").into()),
            };
        }
        let mut routes: Vec<Route> = self
            .local_models(None, cx)
            .into_iter()
            .map(|model| Route {
                to: To::Nowhere,
                on_request: self.config.on_demand,
                id: model.id,
                context: model.context,
            })
            .collect();
        for (server, launch) in &running {
            let to = match (server.read(cx).status(), &launch.remote) {
                (Status::Ready, Some(remote)) => To::Remote(remote.clone()),
                // Unloaded by itself, and the next request loads it again.
                (Status::Ready | Status::Asleep, None) => To::Port(launch.port),
                _ => To::Nowhere,
            };
            let route = Route {
                to,
                on_request: self.config.on_demand,
                id: launch.model.id.clone(),
                context: launch.model.context,
            };
            match routes.iter_mut().find(|known| known.id == route.id) {
                Some(known) => *known = route,
                // Its preset has another name by now, or is gone.
                None => routes.push(route),
            }
        }
        let State::Open(door) = &self.on_demand.state else {
            return;
        };
        let ids: Vec<String> = routes.iter().map(|route| route.id.clone()).collect();
        door.set(routes);
        for id in ids {
            let status = self
                .server_for_id(&id)
                .map(|server| server.read(cx).status());
            // Those that wait for room are not about its last start.
            if let Some(Status::Failed(why)) = status
                && !self.on_demand.waiting.contains(&id)
            {
                door.fail(&id, why.to_string());
            }
        }
    }

    /// Tell the requests that wait for room that nothing starts any more.
    pub(super) fn refuse_waiting(&mut self) {
        let waiting = std::mem::take(&mut self.on_demand.waiting);
        if let State::Open(door) = &self.on_demand.state {
            for id in waiting {
                door.fail(&id, "The servers were stopped in Model Launcher".into());
            }
        }
    }

    /// An app asks for the model `id`, and waits.
    fn on_wake(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let status = |this: &Self, cx: &Context<Self>| {
            let server = this.server_for_id(id);
            server.map_or(Status::Stopped, |server| server.read(cx).status().clone())
        };
        let refusal = match status(self, cx) {
            Status::Ready | Status::Asleep | Status::Starting(_) => return,
            _ if self.servers.quitting => "Model Launcher is closing".to_string(),
            _ if self.on_demand.held.contains(id) => {
                "The server was stopped in Model Launcher. Start it there".to_string()
            }
            _ if self.is_tuned(id) => {
                "Model Launcher is looking for the fastest settings. Try again later".to_string()
            }
            _ if !self.config.on_demand => format!(
                "“{id}” is not running. Start it in Model Launcher, or switch on in its settings that apps may"
            ),
            Status::Stopping | Status::Stopped | Status::Failed(_) => {
                let Some(preset) = self.config.preset_for(id).cloned() else {
                    return;
                };
                if self.waits_for_room(&preset, cx) {
                    self.on_demand.waiting.insert(id.into());
                    return;
                }
                let has_started = self.start_preset(&preset, window, cx);
                match status(self, cx) {
                    Status::Failed(why) if has_started => why.to_string(),
                    _ if has_started => return,
                    Status::Failed(why) => why.to_string(),
                    _ => "The server could not be started".into(),
                }
            }
        };
        if let State::Open(door) = &self.on_demand.state {
            door.fail(id, refusal);
        }
    }

    /// Whether `preset` has to wait, as other models hold the memory it needs. The
    /// one that was not used for longest is then stopped.
    fn waits_for_room(&mut self, preset: &Preset, cx: &mut Context<Self>) -> bool {
        if preset.engine == Engine::Other {
            return false;
        }
        let id = self.config.id_of(preset);
        let mut others = self.servers.running(cx);
        others.retain(|(_, launch)| launch.model.id != id && launch.remote.is_none());
        if others.is_empty() {
            return false;
        }
        let was_just_freed = self.on_demand.freed;
        if was_just_freed.is_some_and(|at| at.elapsed() < MEASURED) {
            return true;
        }
        if self.shortage(preset, cx).is_none() {
            return false;
        }
        let State::Open(door) = &self.on_demand.state else {
            return false;
        };
        let is = |server: &Entity<Server>, status: Status| *server.read(cx).status() == status;
        if others
            .iter()
            .any(|(server, _)| is(server, Status::Stopping))
        {
            return true;
        }
        let unused = others
            .iter()
            .filter(|(server, _)| is(server, Status::Ready) || is(server, Status::Asleep))
            .filter(|(_, launch)| !self.is_tuned(&launch.model.id))
            .filter_map(|(server, launch)| Some((server, door.quiet_for(&launch.model.id)?)))
            .filter(|(_, quiet)| *quiet >= UNUSED)
            .max_by_key(|(_, quiet)| *quiet);
        // Else all are at work, and one of them will be done at some time.
        if let Some((server, _)) = unused {
            server.clone().update(cx, |server, cx| server.stop(cx));
        }
        true
    }

    /// Keep the PC from going to sleep by itself while a model answers.
    fn keep_awake(&self, cx: &Context<Self>) {
        let State::Open(door) = &self.on_demand.state else {
            return;
        };
        let is_busy = |id: &str| door.quiet_for(id).is_none_or(|quiet| quiet < SILENT);
        let mut running = self.servers.running(cx).into_iter();
        let answers = running.any(|(server, launch)| {
            let is_up = matches!(server.read(cx).status(), Status::Ready | Status::Asleep);
            is_up && is_busy(&launch.model.id)
        });
        if self.config.keep_awake && (answers || !self.test.is_none()) {
            system::stay_awake();
        }
    }

    fn stop_if_quiet(&mut self, cx: &mut Context<Self>) {
        // Also written now and then, in case the computer goes down.
        self.usage.save();
        let limit = Duration::from_secs(self.config.idle_stop_secs.0.into());
        let State::Open(door) = &self.on_demand.state else {
            return;
        };
        if !self.config.on_demand || limit.is_zero() || !self.test.is_none() {
            return;
        }
        let quiet: Vec<_> = self
            .servers
            .running(cx)
            .into_iter()
            .filter(|(server, launch)| {
                let status = server.read(cx).status();
                matches!(status, Status::Ready | Status::Asleep)
                    && launch.remote.is_none()
                    && door
                        .quiet_for(&launch.model.id)
                        .is_some_and(|quiet| quiet >= limit)
            })
            .collect();
        for (server, _) in quiet {
            server.update(cx, |server, cx| server.stop(cx));
        }
    }

    /// Add the requests that were done to the history, but not those of a test.
    pub(super) fn count_usage(&mut self, server: &Entity<Server>, cx: &mut Context<Self>) {
        let done = server.update(cx, |server, _| server.take_done());
        let Some(name) = server.read(cx).launch().map(|l| l.preset.clone()) else {
            return;
        };
        if self.test.asks(&name) {
            return;
        }
        for request in done {
            self.usage.add(usage::today(), &name, request);
        }
    }

    pub(super) fn on_demand_rows(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let about: SharedString = match &self.on_demand.state {
            State::Failed(why) => why.clone(),
            _ if self.config.on_demand => format!(
                "Runs “{}”, or the preset whose own model id it asks for. One stopped by hand stays off",
                self.config.main_preset().name
            )
            .into(),
            _ => "The app then has to run, which it also does in the tray".into(),
        };
        let mut rows = vec![ui::row(
            "Start the server when an app asks",
            Some(about),
            Switch::new("on-demand")
                .accessibility_label("Start the server when an app asks")
                .checked(self.config.on_demand)
                .on_change(cx.listener(|this, on: &bool, _, cx| {
                    let config = Config {
                        on_demand: *on,
                        ..this.config.clone()
                    };
                    this.on_demand.held.clear();
                    this.set_config(config, cx);
                })),
        )];
        if self.config.on_demand {
            rows.push(ui::row(
                "Stop it when nobody asks",
                Some("Frees the memory; the next request waits while the model loads".into()),
                div().w(px(180.)).child(
                    Select::new(&self.fields.idle_stop)
                        .accessibility_label("Stop it when nobody asks"),
                ),
            ));
        }
        rows
    }
}
