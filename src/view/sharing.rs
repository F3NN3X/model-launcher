//! The setting that lets other devices use the model.

use gpui_kit::component::{
    WindowExt as _, button::Button, clipboard::Clipboard, h_flex, notification::Notification,
    switch::Switch,
};
use gpui_kit::{
    AnyElement, Context, Div, ParentElement as _, SharedString, Styled as _, Window, px,
};

use super::Launcher;
use crate::{
    config::Config,
    gate::{self, Gate, Way},
    secrets::{self, Secret},
    ui,
};

#[derive(Default)]
pub(super) enum Sharing {
    #[default]
    Off,
    On(Gate),
    Failed(SharedString),
}

/// Beside the engine's own port, which stays closed to other devices.
fn shared_port(port: u16) -> u16 {
    port.checked_add(1).unwrap_or(port - 1)
}

impl Launcher {
    /// Open or close the way in, as the settings and the server ask for.
    pub(super) fn sync_sharing(&mut self, cx: &mut Context<Self>) {
        if !self.config.share {
            self.sharing = Sharing::Off;
            return;
        }
        let running = self.server.read(cx).launch().map(|launch| launch.port);
        let to = running.unwrap_or(self.config.port);
        let Some(key) = secrets::read(Secret::Sharing) else {
            self.sharing = Sharing::Failed("There is no key. Make a new one".into());
            return;
        };
        let way = Way {
            port: shared_port(to),
            to,
            key,
        };
        if matches!(&self.sharing, Sharing::On(gate) if *gate.way() == way) {
            return;
        }
        // Closed first, as the next one may want the same port.
        self.sharing = Sharing::Off;
        let port = way.port;
        self.sharing = match Gate::open(way) {
            Ok(gate) => Sharing::On(gate),
            Err(err) => Sharing::Failed(format!("Port {port} could not be opened: {err}").into()),
        };
        cx.notify();
    }

    fn share(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on && secrets::read(Secret::Sharing).is_none() && !self.renew_key(window, cx) {
            return;
        }
        let config = Config {
            share: on,
            ..self.config.clone()
        };
        self.set_config(config, cx);
        self.sync_sharing(cx);
        cx.notify();
    }

    /// Make a new key, so that the old one opens nothing any more.
    fn renew_key(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let made = secrets::new_key().and_then(|key| secrets::write(Secret::Sharing, Some(&key)));
        if let Err(err) = &made {
            let note = format!("A new key could not be made: {err}");
            window.push_notification(Notification::error(note), cx);
        }
        self.sync_sharing(cx);
        cx.notify();
        made.is_ok()
    }

    pub(super) fn sharing_rows(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let about: SharedString = match &self.sharing {
            Sharing::Failed(why) => why.clone(),
            _ => "Phones and computers in your network, with a key. Not encrypted, so only use it in networks you trust".into(),
        };
        let mut rows = vec![ui::row(
            "Let other devices use the model",
            Some(about),
            Switch::new("share")
                .accessibility_label("Let other devices use the model")
                .checked(self.config.share)
                .on_change(cx.listener(|this, on: &bool, window, cx| this.share(*on, window, cx))),
        )];
        if !self.config.share {
            return rows;
        }
        if let Sharing::On(gate) = &self.sharing {
            let way = gate.way();
            let host = gate::own_address().map_or("this computer's address".into(), |address| {
                address.to_string()
            });
            let address = format!("http://{host}:{}/v1", way.port);
            rows.push(ui::row(
                "Address for them",
                Some(
                    "If Windows asks whether to allow the app, private networks are enough".into(),
                ),
                copied(
                    "copy-shared-address",
                    "Copy the address for other devices",
                    address,
                ),
            ));
            let key = Clipboard::new("copy-key")
                .value(way.key.clone())
                .tooltip("Copy")
                .accessibility_label("Copy the key");
            rows.push(self.key_row(Some(key), cx));
        } else {
            rows.push(self.key_row(None, cx));
        }
        rows
    }

    fn key_row(&self, copy: Option<Clipboard>, cx: &Context<Self>) -> AnyElement {
        ui::row(
            "Key",
            Some(
                "They give it as their API key. A new one shuts out all that have the old one"
                    .into(),
            ),
            h_flex().gap(px(8.)).children(copy).child(
                Button::new("new-key")
                    .label("New key")
                    .accessibility_label("Make a new key")
                    .outline()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.renew_key(window, cx);
                    })),
            ),
        )
    }
}

fn copied(id: &'static str, label: &'static str, value: String) -> Div {
    h_flex()
        .gap(px(4.))
        .child(ui::description(value.clone()))
        .child(
            Clipboard::new(id)
                .value(value)
                .tooltip("Copy")
                .accessibility_label(label),
        )
}
