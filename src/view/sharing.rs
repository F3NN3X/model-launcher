//! The setting that lets other devices use the model.

use std::rc::Rc;

use gpui_kit::component::{
    WindowExt as _, button::Button, clipboard::Clipboard, h_flex, notification::Notification,
    switch::Switch, v_flex,
};
use gpui_kit::{
    AnyElement, Bounds, Context, Div, ParentElement as _, SharedString, Styled as _, Window,
    canvas, fill, point, px, rgb, size,
};
use qrcodegen::{QrCode, QrCodeEcc};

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
        let running = self
            .server
            .read(cx)
            .launch()
            .map(|launch| launch.public_port);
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
            let address_text = address.clone();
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
            rows.push(ui::row(
                "QR code",
                Some(
                    "Holds the address and the key, so show it only to who may use the model"
                        .into(),
                ),
                Button::new("show-qr")
                    .label("Show")
                    .accessibility_label("Show the QR code")
                    .outline()
                    .on_click({
                        let text = format!("{address_text}\n{}", way.key);
                        cx.listener(move |_, _, window, cx| show_code(&text, window, cx))
                    }),
            ));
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

/// Dark on white whatever the theme, as not every phone reads the other way.
fn show_code(text: &str, window: &mut Window, cx: &mut Context<Launcher>) {
    const SIDE: f32 = 280.;
    let Ok(code) = QrCode::encode_text(text, QrCodeEcc::Medium) else {
        return;
    };
    let code = Rc::new(code);
    window.open_alert_dialog(cx, move |alert, _, _| {
        let code = code.clone();
        let picture = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                window.paint_quad(fill(bounds, rgb(0xFFFFFF)));
                // Four empty ones around it belong to the code.
                let step = bounds.size.width / (code.size() + 8) as f32;
                for y in 0..code.size() {
                    for x in (0..code.size()).filter(|x| code.get_module(*x, y)) {
                        let at = |n: i32| step * (n + 4) as f32;
                        let origin = bounds.origin + point(at(x), at(y));
                        // A little larger, so that no lines show between them.
                        let square = size(step + px(0.3), step + px(0.3));
                        window.paint_quad(fill(Bounds::new(origin, square), rgb(0x000000)));
                    }
                }
            },
        )
        .size(px(SIDE));
        alert
            .title("Scan it with the phone's camera")
            .description(
                v_flex()
                    .gap(px(12.))
                    .child("It gives two lines of text: the address, and the key.")
                    .child(h_flex().justify_center().child(picture)),
            )
            .ok_text("Close")
    });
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
