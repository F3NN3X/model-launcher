//! Starting the server when an app asks for the model, and stopping it when
//! nobody does. And counting what it did meanwhile.

use std::time::Duration;

use async_channel::Sender;
use gpui_kit::component::{select::Select, switch::Switch};
use gpui_kit::{
    AnyElement, Context, Entity, ParentElement as _, SharedString, Styled as _, Window, div, px,
};

use super::{Launcher, speed::Test};
use crate::{
    config::Config,
    door::Door,
    server::{Server, Status},
    ui, usage,
};

const POLL: Duration = Duration::from_secs(5);

enum State {
    Closed,
    Open(Door),
    Failed(SharedString),
}

pub(super) struct OnDemand {
    state: State,
    wakes: Sender<()>,
    /// The user stopped the server, so requests do not start it.
    pub held: bool,
}

impl OnDemand {
    pub fn new(window: &mut Window, cx: &mut Context<Launcher>) -> Self {
        let (wakes, woken) = async_channel::unbounded();
        cx.spawn_in(window, async move |this, cx| {
            while woken.recv().await.is_ok() {
                // Several requests may wait for the same start.
                while woken.try_recv().is_ok() {}
                if this
                    .update_in(cx, |this, window, cx| this.on_wake(window, cx))
                    .is_err()
                {
                    return;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL).await;
                if this.update(cx, |this, cx| this.stop_if_quiet(cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        Self {
            state: State::Closed,
            wakes,
            held: false,
        }
    }

    /// The port that this app holds for it.
    pub fn port(&self) -> Option<u16> {
        match &self.state {
            State::Open(door) => Some(door.port()),
            _ => None,
        }
    }

    /// Whether a request would start the server.
    pub fn waits(&self) -> bool {
        matches!(self.state, State::Open(_)) && !self.held
    }
}

impl Launcher {
    /// Open or close the port that apps ask at, and lead it to the engine.
    pub(super) fn sync_on_demand(&mut self, cx: &mut Context<Self>) {
        let server = self.server.read(cx);
        let running = server.launch();
        let wanted = match running {
            // The engine itself is at the apps' port, or it is not.
            Some(launch) => (launch.port != launch.public_port).then_some(launch.public_port),
            None => self.config.on_demand.then_some(self.config.port),
        };
        let Some(port) = wanted else {
            self.on_demand.state = State::Closed;
            return;
        };
        if self.on_demand.port() != Some(port) {
            // Closed first, as it may hold what the next one needs.
            self.on_demand.state = State::Closed;
            self.on_demand.state = match Door::open(port, self.on_demand.wakes.clone()) {
                Ok(door) => State::Open(door),
                Err(err) => State::Failed(format!("Port {port} could not be opened: {err}").into()),
            };
        }
        let State::Open(door) = &self.on_demand.state else {
            return;
        };
        let context = running.map_or(self.config.on_demand_preset().context.0, |launch| {
            launch.model.context
        });
        door.set_context(context);
        let engine = match server.status() {
            // Unloaded by itself, and the next request loads it again.
            Status::Ready | Status::Asleep => running.map(|launch| launch.port),
            _ => None,
        };
        door.lead_to(engine);
        if let Status::Failed(why) = server.status() {
            door.fail(why.to_string());
        }
    }

    /// An app asks for the model, and waits.
    fn on_wake(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let refusal = match self.server.read(cx).status() {
            Status::Ready | Status::Asleep | Status::Starting(_) => return,
            _ if self.on_demand.held => {
                "The server was stopped in Model Launcher. Start it there".to_string()
            }
            Status::Stopping | Status::Stopped | Status::Failed(_) => {
                let preset = self.config.on_demand_preset().clone();
                if self.start_preset(&preset, window, cx) {
                    return;
                }
                match self.server.read(cx).status() {
                    Status::Failed(why) => why.to_string(),
                    _ => "The server could not be started".into(),
                }
            }
        };
        if let State::Open(door) = &self.on_demand.state {
            door.fail(refusal);
        }
    }

    fn stop_if_quiet(&mut self, cx: &mut Context<Self>) {
        // Also written now and then, in case the computer goes down.
        self.usage.save();
        let limit = u64::from(self.config.idle_stop_secs.0);
        let State::Open(door) = &self.on_demand.state else {
            return;
        };
        let is_up = matches!(
            self.server.read(cx).status(),
            Status::Ready | Status::Asleep
        );
        if self.config.on_demand
            && limit > 0
            && is_up
            && self.test == Test::None
            && door.quiet_for() >= Duration::from_secs(limit)
        {
            self.server.update(cx, |server, cx| server.stop(cx));
        }
    }

    pub(super) fn stop_by_hand(&mut self, cx: &mut Context<Self>) {
        self.on_demand.held = true;
        self.server.update(cx, |server, cx| server.stop(cx));
    }

    /// Add the requests that were done to the history, but not those of a test.
    pub(super) fn count_usage(&mut self, server: &Entity<Server>, cx: &mut Context<Self>) {
        let done = server.update(cx, |server, _| server.take_done());
        if done.is_empty() || matches!(self.test, Test::Running(_)) {
            return;
        }
        let Some(name) = server.read(cx).launch().map(|l| l.preset.clone()) else {
            return;
        };
        for request in done {
            self.usage.add(usage::today(), &name, request);
        }
    }

    pub(super) fn on_demand_rows(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let about: SharedString = match &self.on_demand.state {
            State::Failed(why) => why.clone(),
            _ if self.config.on_demand => format!(
                "Runs “{}”, the preset that ran last. Stopping it by hand keeps it off",
                self.config.on_demand_preset().name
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
                    this.on_demand.held = false;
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
