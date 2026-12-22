//! The setting for the Hugging Face token.

use gpui_kit::component::{
    WindowExt as _, button::Button, h_flex, input::Input, notification::Notification,
};
use gpui_kit::{
    AppContext as _, Context, Div, ParentElement as _, SharedString, Styled as _, Window, div, px,
};

use super::Launcher;
use crate::{
    hub,
    secrets::{self, Secret},
    ui,
};

const TOKENS_PAGE: &str = "https://huggingface.co/settings/tokens";

#[derive(Clone, PartialEq)]
pub(super) enum Token {
    None,
    /// Saved, and not checked in this run.
    Saved,
    Checking,
    /// Accepted, for the account of this name.
    Accepted(SharedString),
    Refused,
    /// It could not be checked.
    Unknown(SharedString),
}

impl Token {
    /// Use the token saved before, if there is one.
    pub fn load() -> Self {
        let token = secrets::read(Secret::HuggingFace);
        let state = match token {
            Some(_) => Self::Saved,
            None => Self::None,
        };
        hub::set_token(token);
        state
    }
}

impl Launcher {
    pub(super) fn save_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let token = self.fields.token.read(cx).value().trim().to_string();
        if token.is_empty() {
            return;
        }
        if !hub::is_token(&token) {
            let note = "That is not a Hugging Face token. They start with hf_.";
            window.push_notification(Notification::error(note), cx);
            return;
        }
        self.store_token(Some(token), window, cx);
    }

    fn store_token(&mut self, token: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(err) = secrets::write(Secret::HuggingFace, token.as_deref()) {
            let note = format!("Windows did not change the saved token: {err}");
            window.push_notification(Notification::error(note), cx);
            return;
        }
        self.fields
            .token
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.token = Token::load();
        self.forget_hub();
        self.check_token(cx);
        cx.notify();
    }

    /// Ask Hugging Face whose token it is, unless that is known.
    pub(super) fn check_token(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.token, Token::Saved | Token::Unknown(_)) {
            return;
        }
        let Some(token) = secrets::read(Secret::HuggingFace) else {
            return;
        };
        self.token = Token::Checking;
        cx.spawn(async move |this, cx| {
            let account = cx
                .background_spawn(async move { hub::account(&token) })
                .await;
            let _ = this.update(cx, |this, cx| {
                // Another one may have been saved, or this one removed.
                if this.token == Token::Checking {
                    this.token = match account {
                        Ok(Some(name)) => Token::Accepted(name.into()),
                        Ok(None) => Token::Refused,
                        Err(err) => Token::Unknown(format!("{err:#}").into()),
                    };
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn token_card(&self, cx: &mut Context<Self>) -> Div {
        let about: SharedString = match &self.token {
            Token::None => {
                "Only for models that need access. A token that may read is enough".into()
            }
            Token::Saved => "Saved".into(),
            Token::Checking => "Saved · checking it…".into(),
            Token::Accepted(name) => format!("Saved · signed in as {name}").into(),
            Token::Refused => "Hugging Face does not accept the saved token".into(),
            Token::Unknown(why) => format!("Saved, but it could not be checked: {why}").into(),
        };
        let control = if self.token == Token::None {
            h_flex()
                .gap(px(8.))
                .child(
                    div()
                        .w(px(230.))
                        .child(Input::new(&self.fields.token).aria_label("Hugging Face token")),
                )
                .child(
                    Button::new("save-token")
                        .label("Save")
                        .accessibility_label("Save the token")
                        .outline()
                        .on_click(cx.listener(|this, _, window, cx| this.save_token(window, cx))),
                )
                .child(
                    Button::new("get-token")
                        .label("Get one…")
                        .accessibility_label("Get a token on Hugging Face")
                        .outline()
                        .on_click(|_, _, cx| cx.open_url(TOKENS_PAGE)),
                )
        } else {
            h_flex().child(
                Button::new("remove-token")
                    .label("Remove")
                    .accessibility_label("Remove the token")
                    .outline()
                    .on_click(
                        cx.listener(|this, _, window, cx| this.store_token(None, window, cx)),
                    ),
            )
        };
        ui::card([ui::row("Access token", Some(about), control)])
    }
}
