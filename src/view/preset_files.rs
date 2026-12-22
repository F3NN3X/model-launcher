//! Writing the presets to a file, and taking presets from one.

use std::{fs, path::PathBuf};

use anyhow::{Context as _, Result};
use gpui_kit::component::{WindowExt as _, button::Button, h_flex, notification::Notification};
use gpui_kit::{Context, Div, ParentElement as _, PathPromptOptions, Styled as _, Window, px};

use super::Launcher;
use crate::{files, preset_file, ui};

const FILE_NAME: &str = "model-launcher-presets.toml";
/// Far more than any file of presets.
const LARGEST: u64 = 1 << 20;

impl Launcher {
    pub(super) fn preset_files_card(&self, cx: &Context<Self>) -> Div {
        let buttons = h_flex()
            .gap(px(8.))
            .child(
                Button::new("import-presets")
                    .label("Import…")
                    .accessibility_label("Import presets from a file")
                    .outline()
                    .on_click(cx.listener(|this, _, window, cx| this.import_presets(window, cx))),
            )
            .child(
                Button::new("export-presets")
                    .label("Export…")
                    .accessibility_label("Export presets to a file")
                    .outline()
                    .on_click(cx.listener(|this, _, window, cx| this.export_presets(window, cx))),
            );
        ui::card([ui::row(
            "Presets in a file",
            Some(
                "All of them, to keep or to use on another computer. The models are not in it"
                    .into(),
            ),
            buttons,
        )])
    }

    fn export_presets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_new_path(&files::home(), Some(FILE_NAME));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(picked) = picked.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                let note = match picked.map(|path| path.map(|path| this.write_presets(path))) {
                    Ok(None) => return,
                    Ok(Some(Ok(path))) => {
                        Notification::success(format!("The presets are in {}", path.display()))
                    }
                    Ok(Some(Err(err))) | Err(err) => {
                        Notification::error(format!("The presets were not exported: {err:#}"))
                    }
                };
                window.push_notification(note, cx);
            });
        })
        .detach();
    }

    fn write_presets(&self, path: PathBuf) -> Result<PathBuf> {
        files::write_atomic(&path, &preset_file::write(&self.config.presets)?)?;
        Ok(path)
    }

    fn import_presets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(picked) = picked.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                let path = match picked {
                    Ok(paths) => paths.and_then(|paths| paths.into_iter().next()),
                    Err(err) => {
                        let note = format!("The file dialog did not open: {err:#}");
                        return window.push_notification(Notification::error(note), cx);
                    }
                };
                let Some(path) = path else { return };
                let note = this.read_presets(path, window, cx).unwrap_or_else(|err| {
                    Notification::error(format!("No presets were imported: {err:#}"))
                });
                window.push_notification(note, cx);
            });
        })
        .detach();
    }

    /// Add the presets in the file, and say what there is to know about them.
    fn read_presets(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Notification> {
        let size = fs::metadata(&path)?.len();
        anyhow::ensure!(size <= LARGEST, "The file is too large to hold presets");
        let text = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
        let presets = preset_file::read(&text)?;
        let (config, added) = preset_file::add(self.config.clone(), presets);
        self.set_config(config, cx);
        self.sync(true, window, cx);
        // They go into the engine's command as they are, and are not from here.
        let odd: Vec<_> = added
            .iter()
            .filter(|p| !p.extra_options.trim().is_empty() || !p.server.is_empty())
            .map(|p| p.name.as_str())
            .collect();
        let what = match added.len() {
            0 => "All of its presets are here already".into(),
            1 => "1 preset was added".into(),
            n => format!("{n} presets were added"),
        };
        Ok(if odd.is_empty() {
            Notification::success(what)
        } else {
            Notification::warning(format!(
                "{what}. Look at the extra options and the server address of {} before you start it",
                odd.join(", ")
            ))
        })
    }
}
