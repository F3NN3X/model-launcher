//! Telling about a newer version of this app, and installing it.

use gpui_kit::component::{
    Disableable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    notification::Notification,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, ParentElement as _, SharedString, Styled as _, Window, px,
};

use super::Launcher;
use crate::{
    ui,
    updates::{self, Update},
};

#[derive(Clone, Default, PartialEq)]
pub(super) enum AppUpdate {
    #[default]
    Unknown,
    Looking,
    Newest,
    Here(Update),
    Installing(Update),
    Failed(SharedString),
}

impl Launcher {
    pub(super) fn look_for_app_update(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.app_update,
            AppUpdate::Looking | AppUpdate::Installing(_)
        ) {
            return;
        }
        self.app_update = AppUpdate::Looking;
        cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async { updates::look() }).await;
            let _ = this.update(cx, |this, cx| {
                this.app_update = match found {
                    Ok(Some(update)) => AppUpdate::Here(update),
                    Ok(None) => AppUpdate::Newest,
                    Err(err) => AppUpdate::Failed(format!("{err:#}").into()),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn has_app_update(&self) -> bool {
        matches!(
            self.app_update,
            AppUpdate::Here(_) | AppUpdate::Installing(_)
        )
    }

    /// Download the installer, start it, and make way for it.
    fn install_app(&mut self, update: Update, window: &mut Window, cx: &mut Context<Self>) {
        let Some(installer) = update.installer.clone() else {
            return;
        };
        self.app_update = AppUpdate::Installing(update.clone());
        cx.spawn_in(window, async move |this, cx| {
            let started = cx
                .background_spawn(async move {
                    let file = updates::download(&installer)?;
                    updates::install(&file)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match started {
                Ok(()) => this
                    .server
                    .update(cx, |server, cx| server.stop_and_quit(cx)),
                Err(err) => {
                    this.app_update = AppUpdate::Here(update);
                    let note = format!("The update was not installed: {err:#}");
                    window.push_notification(Notification::error(note), cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn app_version_row(&self, cx: &Context<Self>) -> AnyElement {
        let runs = self.server.read(cx).launch().is_some();
        let about: SharedString = match &self.app_update {
            AppUpdate::Unknown | AppUpdate::Looking => "Looking for a newer version…".into(),
            AppUpdate::Newest => "This is the newest version".into(),
            AppUpdate::Here(update) if update.installer.is_none() => format!(
                "{} is out. This copy was not installed, so get the new one from its page",
                update.version
            )
            .into(),
            AppUpdate::Here(update) if runs => {
                format!("{} is out. Installing it stops the server", update.version).into()
            }
            AppUpdate::Here(update) => format!("{} is out", update.version).into(),
            AppUpdate::Installing(update) => format!("Downloading {}…", update.version).into(),
            AppUpdate::Failed(why) => why.clone(),
        };
        let mut buttons = Vec::new();
        match &self.app_update {
            AppUpdate::Here(update) | AppUpdate::Installing(update) => {
                let notes = update.notes.clone();
                buttons.push(
                    Button::new("app-notes")
                        .label("What's new")
                        .accessibility_label("What's new in Model Launcher")
                        .outline()
                        .on_click(move |_, _, cx| cx.open_url(&notes)),
                );
                if update.installer.is_some() {
                    let update = update.clone();
                    buttons.push(
                        Button::new("install-app")
                            .label("Install")
                            .accessibility_label("Install the new Model Launcher")
                            .primary()
                            .disabled(matches!(self.app_update, AppUpdate::Installing(_)))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.install_app(update.clone(), window, cx)
                            })),
                    );
                }
            }
            state => buttons.push(
                Button::new("look-for-app")
                    .label("Look again")
                    .accessibility_label("Look for a newer Model Launcher")
                    .outline()
                    .disabled(*state == AppUpdate::Looking)
                    .on_click(cx.listener(|this, _, _, cx| this.look_for_app_update(cx))),
            ),
        }
        ui::row(
            format!("Model Launcher {}", updates::VERSION),
            Some(about),
            h_flex().gap(px(8.)).children(buttons),
        )
    }
}
