//! The servers that run at the same time: the one for the name that presets
//! share, and those of the presets with a model id of their own.

use std::collections::HashMap;

use gpui_kit::component::{WindowExt as _, notification::Notification};
use gpui_kit::{AppContext as _, Context, Entity, EntityId, Window};

use super::Launcher;
use crate::{
    apps::LocalModel,
    launch::Launch,
    preset::Preset,
    server::{Server, Status},
    system,
};

/// More than any PC has the memory for.
const MOST_BESIDE: usize = 8;

pub(super) struct Servers {
    main: Entity<Server>,
    beside: Vec<Entity<Server>>,
    /// Which of them has the log and state of which model id.
    slots: HashMap<String, usize>,
    /// Never runs; shown for a preset that has not run yet.
    idle: Entity<Server>,
    /// Each one's status before the last change, to tell the user about a new one.
    pub seen: HashMap<EntityId, Status>,
    /// The app ends once all have stopped.
    pub quitting: bool,
}

impl Servers {
    pub fn new(cx: &mut Context<Launcher>) -> Self {
        Self {
            main: cx.new(|_| Server::new()),
            beside: (0..MOST_BESIDE)
                .map(|_| cx.new(|_| Server::new()))
                .collect(),
            slots: HashMap::new(),
            idle: cx.new(|_| Server::new()),
            seen: HashMap::new(),
            quitting: false,
        }
    }

    pub fn all(&self) -> impl Iterator<Item = &Entity<Server>> {
        std::iter::once(&self.main).chain(&self.beside)
    }

    /// Those that run, with what they run.
    pub fn running(&self, cx: &gpui_kit::App) -> Vec<(Entity<Server>, Launch)> {
        self.all()
            .filter_map(|server| Some((server.clone(), server.read(cx).launch()?.clone())))
            .collect()
    }

    pub fn any_runs(&self, cx: &gpui_kit::App) -> bool {
        self.all().any(|server| server.read(cx).launch().is_some())
    }

    /// The one for `id`, taking one that is free if there is none yet.
    fn take(&mut self, id: &str, cx: &gpui_kit::App) -> Option<Entity<Server>> {
        if let Some(ix) = self.slots.get(id) {
            return Some(self.beside[*ix].clone());
        }
        let is_taken = |ix: &usize| self.slots.values().any(|taken| taken == ix);
        let runs = |ix: &usize| self.beside[*ix].read(cx).launch().is_some();
        let free = (0..self.beside.len()).find(|ix| !is_taken(ix));
        // Else one whose log nobody needs any more.
        let free = free.or_else(|| (0..self.beside.len()).find(|ix| !runs(ix)))?;
        self.slots.retain(|_, taken| *taken != free);
        self.slots.insert(id.into(), free);
        Some(self.beside[free].clone())
    }
}

impl Launcher {
    pub(super) fn server_of(&self, preset: &Preset) -> Option<&Entity<Server>> {
        self.server_for_id(self.config.id_of(preset))
    }

    pub(super) fn server_for_id(&self, id: &str) -> Option<&Entity<Server>> {
        if id == self.config.model_id {
            return Some(&self.servers.main);
        }
        let ix = self.servers.slots.get(id)?;
        self.servers.beside.get(*ix)
    }

    /// The one that the selected preset runs on, or would.
    pub(super) fn shown_server(&self) -> &Entity<Server> {
        self.server_of(self.config.preset())
            .unwrap_or(&self.servers.idle)
    }

    pub(super) fn main_server(&self) -> &Entity<Server> {
        &self.servers.main
    }

    /// Start the selected preset, replacing the server that has its name if there
    /// is one. Whether nothing kept it from that.
    pub(super) fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.start_preset(&self.config.preset().clone(), window, cx)
    }

    pub(super) fn start_preset(
        &mut self,
        preset: &Preset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let id = self.config.id_of(preset).to_string();
        self.leave_tuning(&id);
        self.launch_preset(preset, true, window, cx)
    }

    /// Start `preset`, which without `is_kept` only has settings to try out: apps
    /// are not told of them.
    pub(super) fn launch_preset(
        &mut self,
        preset: &Preset,
        is_kept: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let id = self.config.id_of(preset).to_string();
        let is_shared = self.config.is_shared(preset);
        let server = match is_shared {
            true => Some(self.servers.main.clone()),
            false => self.servers.take(&id, cx),
        };
        let Some(server) = server else {
            let note = "Too many models run at the same time. Stop one first";
            window.push_notification(Notification::error(note), cx);
            return false;
        };
        let running = server.read(cx).launch().cloned();
        // One elsewhere has no port of its own here.
        let own_port = running.as_ref().filter(|running| running.remote.is_none());
        let own_port = own_port.map(|running| running.port);
        let own_ports: Vec<u16> = self
            .servers
            .running(cx)
            .iter()
            .map(|(_, launch)| launch.port)
            .chain(self.on_demand.port())
            .collect();
        let mut launch = Launch::new(&self.config, preset).with_key();
        if launch.remote.is_none() {
            let port = own_port.unwrap_or_else(|| free_port(launch.public_port, &own_ports));
            launch = launch.on_port(port);
        }
        match (
            crate::launch::problem(&self.config, preset, &own_ports),
            &running,
        ) {
            // The running server is fine, so its status stays as it is.
            (Some(why), Some(_)) => {
                window.push_notification(Notification::error(why), cx);
                return false;
            }
            (Some(why), None) => {
                server.update(cx, |server, cx| server.refuse(why, cx));
                return false;
            }
            (None, _) => {}
        }
        self.on_demand.held.remove(&id);
        if is_shared && is_kept {
            self.set_config(
                crate::config::Config {
                    last_run: Some(preset.name.clone()),
                    ..self.config.clone()
                },
                cx,
            );
        }
        if is_kept {
            self.update_apps(self.local_models(Some(&launch), cx), window, cx);
        }
        server.update(cx, |server, cx| match running {
            Some(_) => server.restart(launch, cx),
            None => server.start(launch, cx),
        });
        self.check_apps(cx);
        true
    }

    /// Start what ran on `server` before, in place of what runs now.
    pub(super) fn relaunch(
        &mut self,
        server: &Entity<Server>,
        launch: Launch,
        cx: &mut Context<Self>,
    ) {
        let taken = self.servers.running(cx).into_iter();
        let taken: Vec<u16> = taken
            .map(|(_, launch)| launch.port)
            .chain(self.on_demand.port())
            .collect();
        let own = server.read(cx).launch().map(|now| now.port);
        let is_running = own.is_some();
        let port = own.unwrap_or_else(|| free_port(launch.public_port, &taken));
        let launch = launch.on_port(port);
        server.update(cx, |server, cx| match is_running {
            true => server.restart(launch, cx),
            false => server.start(launch, cx),
        });
    }

    /// What the apps are told of: the model under the shared name first, then
    /// those with names of their own. `starting` is about to run.
    pub(super) fn local_models(
        &self,
        starting: Option<&Launch>,
        cx: &gpui_kit::App,
    ) -> Vec<LocalModel> {
        let running = self.servers.running(cx);
        let model = |preset: &Preset| {
            let id = self.config.id_of(preset);
            let now = starting
                .into_iter()
                .chain(running.iter().map(|(_, launch)| launch))
                .find(|launch| launch.model.id == id && launch.public_port == self.config.port);
            // Settings that are only tried are not for them.
            let now = match self.is_tuned(id) {
                true => self.before_tuning(id),
                false => now,
            };
            now.map_or_else(
                || Launch::new(&self.config, preset).model,
                |launch| launch.model.clone(),
            )
        };
        let mut models: Vec<LocalModel> = Vec::new();
        let main = self.config.main_preset();
        for preset in std::iter::once(main).chain(self.config.beside()) {
            let id = self.config.id_of(preset);
            if models.iter().all(|model| model.id != id) {
                models.push(model(preset));
            }
        }
        models
    }

    /// Stop the server; requests do not start it again.
    pub(super) fn stop_by_hand(&mut self, server: &Entity<Server>, cx: &mut Context<Self>) {
        if let Some(id) = server.read(cx).launch().map(|l| l.model.id.clone()) {
            self.leave_tuning(&id);
            self.on_demand.held.insert(id);
        }
        server.update(cx, |server, cx| server.stop(cx));
    }

    pub(super) fn stop_all_by_hand(&mut self, cx: &mut Context<Self>) {
        for (server, _) in self.servers.running(cx) {
            self.stop_by_hand(&server, cx);
        }
        self.refuse_waiting();
    }

    /// End the app once every server has ended well.
    pub(super) fn quit(&mut self, cx: &mut Context<Self>) {
        self.servers.quitting = true;
        self.stop_all_by_hand(cx);
        self.quit_if_done(cx);
    }

    pub(super) fn quit_if_done(&mut self, cx: &mut Context<Self>) {
        if self.servers.quitting && !self.servers.any_runs(cx) {
            cx.quit();
        }
    }

    /// The state of all in a few words, for the tray.
    pub(super) fn headline(&self, cx: &gpui_kit::App) -> String {
        match &self.servers.running(cx)[..] {
            [] => self.shown_server().read(cx).headline(),
            [(only, _)] => only.read(cx).headline(),
            several => format!("Running {} models", several.len()),
        }
    }
}

/// A port for an engine: the first after the one for apps and the one for other
/// devices that nobody listens on.
fn free_port(public: u16, own: &[u16]) -> u16 {
    (public..=u16::MAX)
        .skip(2)
        .chain(20_000..30_000)
        .find(|port| !own.contains(port) && system::port_owner(*port).is_none())
        .unwrap_or(public)
}
