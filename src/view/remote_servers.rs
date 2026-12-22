//! Servers that something else runs, such as Ollama: finding them, and making
//! presets for the models they have.

use std::time::{Duration, Instant};

use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _, button::Button, h_flex, input::Input,
    notification::Notification,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, IntoElement, ParentElement as _, Styled as _,
    Window, div, px,
};

use super::Launcher;
use crate::{
    engine::Engine,
    preset::Preset,
    remote::{self, Found},
    secrets::{self, Secret},
    ui,
};

const FRESH: Duration = Duration::from_secs(20);
/// Models listed of one server; more are found by typing on its own page.
const MOST: usize = 200;

#[derive(Default)]
pub(super) struct RemoteServers {
    found: Vec<Found>,
    looked: Option<Instant>,
    /// The address of the one whose models are shown.
    open: Option<String>,
    is_connecting: bool,
}

impl Launcher {
    /// Look for the usual ones on this computer, unless that was just done.
    pub(super) fn look_for_servers(&mut self, cx: &mut Context<Self>) {
        let servers = &mut self.remote_servers;
        if servers.looked.is_some_and(|at| at.elapsed() < FRESH) {
            return;
        }
        servers.looked = Some(Instant::now());
        cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async { remote::look() }).await;
            let _ = this.update(cx, |this, cx| {
                let servers = &mut this.remote_servers;
                // Those that were given by their address stay.
                servers
                    .found
                    .retain(|old| found.iter().all(|new| new.address != old.address));
                servers.found.splice(0..0, found);
                cx.notify();
            });
        })
        .detach();
    }

    /// Ask the server at the address in the field for its models.
    pub(super) fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.fields.server.read(cx).value().to_string();
        let (host, port) = match remote::parse(&text) {
            Ok(place) => place,
            Err(why) => {
                return window.push_notification(Notification::error(why.to_string()), cx);
            }
        };
        if port == self.config.port && remote::is_here(&host) {
            let note = "That is this app's own address";
            return window.push_notification(Notification::error(note), cx);
        }
        let address = remote::address(&host, port);
        let typed = self.fields.server_key.read(cx).value().trim().to_string();
        let secret = Secret::Server(address.clone());
        let key = if typed.is_empty() {
            secrets::read(secret)
        } else {
            Some(typed.clone())
        };
        self.remote_servers.is_connecting = true;
        cx.spawn_in(window, async move |this, cx| {
            let models = cx
                .background_spawn({
                    let address = address.clone();
                    async move { remote::models(&address, key.as_deref()) }
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.remote_servers.is_connecting = false;
                cx.notify();
                let models = match models {
                    Ok(models) => models,
                    Err(why) => {
                        let note = Notification::error(format!("{why:#}"));
                        return window.push_notification(note, cx);
                    }
                };
                if !typed.is_empty()
                    && let Err(err) = secrets::write(Secret::Server(address.clone()), Some(&typed))
                {
                    let note = format!("Windows did not keep the key: {err}");
                    window.push_notification(Notification::error(note), cx);
                }
                for field in [&this.fields.server, &this.fields.server_key] {
                    field.update(cx, |state, cx| state.set_value("", window, cx));
                }
                let servers = &mut this.remote_servers;
                servers.found.retain(|old| old.address != address);
                servers.found.push(Found {
                    name: host,
                    address: address.clone(),
                    models,
                });
                servers.open = Some(address);
            });
        })
        .detach();
        cx.notify();
    }

    fn add_preset_on(
        &mut self,
        server: &str,
        model: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preset = Preset {
            name: model.into(),
            server: server.into(),
            ..Preset::default().with_model(Engine::Other, model.into())
        };
        // As for a model of this computer; see `add_preset_for`.
        let config = self.config.clone();
        let config = match &config.presets[..] {
            [only] if only.model.is_empty() => config.with_preset(|_| preset),
            _ => config.with_added(preset),
        };
        self.replace_presets(config, window, cx);
    }

    pub(super) fn remote_section(&self, cx: &Context<Self>) -> Div {
        let servers = &self.remote_servers;
        let mut rows = Vec::new();
        for (ix, found) in servers.found.iter().enumerate() {
            let is_open = servers.open.as_ref() == Some(&found.address);
            let count = match found.models.len() {
                1 => "1 model".into(),
                n => format!("{n} models"),
            };
            let button = Button::new(("server-models", ix))
                .label(if is_open { "Hide" } else { "Models" })
                .accessibility_label(format!("Models on {}", found.name))
                .outline()
                .small()
                .disabled(found.models.is_empty())
                .on_click(cx.listener({
                    let address = found.address.clone();
                    move |this, _, _, cx| {
                        let open = &mut this.remote_servers.open;
                        *open = (open.as_ref() != Some(&address)).then(|| address.clone());
                        cx.notify();
                    }
                }));
            rows.push(ui::row(
                found.name.clone(),
                Some(format!("{} · {count}", found.address).into()),
                button,
            ));
            if is_open {
                rows.extend(
                    found
                        .models
                        .iter()
                        .take(MOST)
                        .enumerate()
                        .map(|(ix, model)| remote_model_row(ix, &found.address, model, cx)),
                );
            }
        }
        let connect =
            h_flex()
                .gap(px(8.))
                .child(
                    div().w(px(210.)).child(
                        Input::new(&self.fields.server).aria_label("Address of another server"),
                    ),
                )
                .child(div().w(px(130.)).child(
                    Input::new(&self.fields.server_key).aria_label("Key, if it asks for one"),
                ))
                .child(
                    Button::new("connect-server")
                        .label("Connect")
                        .outline()
                        .disabled(servers.is_connecting)
                        .on_click(cx.listener(|this, _, window, cx| this.connect(window, cx))),
                );
        rows.push(ui::row(
            "Another address",
            Some("On this computer or in your network".into()),
            connect,
        ));
        ui::section(
            "Servers you already have",
            Some("Ollama and LM Studio are found while they run"),
            ui::card(rows),
        )
    }
}

fn remote_model_row(ix: usize, server: &str, model: &str, cx: &Context<Launcher>) -> AnyElement {
    let (server, model) = (server.to_string(), model.to_string());
    h_flex()
        .justify_between()
        .gap(px(16.))
        .pl(px(32.))
        .pr(px(16.))
        .py(px(6.))
        .child(ui::description(model.clone()).flex_1().min_w_0())
        .child(
            Button::new(("remote-preset", ix))
                .label("Create preset")
                .accessibility_label(format!("Create preset for {model}"))
                .outline()
                .small()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.add_preset_on(&server, &model, window, cx)
                })),
        )
        .into_any_element()
}
