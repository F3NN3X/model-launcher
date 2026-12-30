//! The engines: which version is in use, and installing and updating them.

use std::time::{Duration, Instant};

use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    notification::Notification,
    v_flex,
};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div, px,
};

use super::Launcher;
use crate::{
    engine::Engine,
    engines::{self, Check, Release},
    jobs::{Work, gib},
    ui,
};

/// How long an answer about the newest versions is good for.
const FRESH: Duration = Duration::from_secs(15 * 60);
const POLL: Duration = Duration::from_millis(200);

/// What is known about one engine.
#[derive(Default)]
struct Known {
    latest: Option<Result<Release, SharedString>>,
    /// The version of the user's own copy, where it tells one.
    own: Option<String>,
}

#[derive(Default)]
pub(super) struct Engines {
    /// In the order of [`Engine::ALL`].
    known: [Known; Engine::ALL.len()],
    asked: Option<Instant>,
    /// What Basalt says about this PC.
    checks: Option<Result<Vec<Check>, SharedString>>,
    checking: bool,
}

impl Launcher {
    /// Look for newer versions, unless that was just done.
    pub(super) fn check_engines(&mut self, cx: &mut Context<Self>) {
        if self.engines.asked.is_some_and(|at| at.elapsed() < FRESH) {
            return;
        }
        self.engines.asked = Some(Instant::now());
        let dirs = Engine::ALL.map(|engine| self.config.own_engine_dir(engine).to_path_buf());
        cx.spawn(async move |this, cx| {
            // The right version depends on the card.
            let pc = loop {
                match this.update(cx, |this, cx| this.pc(cx)) {
                    Ok(Some(pc)) => break pc,
                    Ok(None) => cx.background_executor().timer(POLL).await,
                    Err(_) => return,
                }
            };
            let compute = pc.map(|pc| pc.compute);
            for (engine, dir) in Engine::ALL.into_iter().zip(dirs) {
                let known = cx
                    .background_spawn(async move {
                        Known {
                            latest: Some(
                                engines::latest(engine, compute)
                                    .map_err(|err| format!("{err:#}").into()),
                            ),
                            own: engines::version_of(engine, &dir),
                        }
                    })
                    .await;
                let updated = this.update(cx, |this, cx| {
                    // So that it is tried again the next time the page opens.
                    if matches!(known.latest, Some(Err(_))) {
                        this.engines.asked = None;
                    }
                    this.engines.known[engine as usize] = known;
                    cx.notify();
                });
                if updated.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// The newer version of an engine that the app installed. Not one that is
    /// there already, which the user has gone back from.
    fn update_of(&self, engine: Engine) -> Option<&Release> {
        let current = self.config.managed_version(engine)?;
        let latest = self.engines.known[engine as usize].latest.as_ref()?;
        latest
            .as_ref()
            .ok()
            .filter(|r| r.version != current && !engines::installed(engine).contains(&r.version))
    }

    pub(super) fn has_engine_updates(&self) -> bool {
        Engine::ALL
            .into_iter()
            .any(|engine| self.update_of(engine).is_some())
    }

    fn install(&mut self, release: Release, cx: &mut Context<Self>) {
        self.jobs.update(cx, |jobs, cx| {
            if !jobs.installs(release.engine) {
                let work = Work::Install {
                    version: release.version,
                    archive: release.archive,
                    more: release.more,
                };
                jobs.start(release.engine, engines::downloads(release.engine), work, cx);
            }
        });
    }

    /// Use the app's `version` of the engine, or the user's copy without one.
    fn use_version(&mut self, engine: Engine, version: Option<String>, cx: &mut Context<Self>) {
        self.set_config(self.config.clone().with_managed(engine, version), cx);
        self.engines.checks = None;
    }

    /// A version is installed: use it, and keep only the one before besides.
    pub(super) fn on_engine_installed(
        &mut self,
        engine: Engine,
        version: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.config.managed_version(engine).map(str::to_string);
        self.use_version(engine, Some(version.into()), cx);
        let running = self.servers.running(cx);
        for old in engines::installed(engine) {
            let keep = old == version
                || Some(&old) == before.as_ref()
                || running
                    .iter()
                    .any(|(_, launch)| launch.dir == engines::dir(engine, &old));
            if keep {
                continue;
            }
            if let Err(err) = engines::remove(engine, &old) {
                let note = format!("{} {old} was not deleted: {err:#}", engine.name());
                window.push_notification(Notification::warning(note), cx);
            }
        }
    }

    fn check_pc(&mut self, cx: &mut Context<Self>) {
        self.engines.checking = true;
        let dir = self.config.engine_dir(Engine::Basalt);
        cx.spawn(async move |this, cx| {
            let checks = cx
                .background_spawn(async move { engines::doctor(&dir) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.engines.checks = Some(checks.map_err(|err| format!("{err:#}").into()));
                this.engines.checking = false;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn engines_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let header = ui::page_header(
            "Engines",
            "The servers that run the models",
            Button::new("look-for-updates")
                .label("Look for updates")
                .outline()
                .small()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.engines.asked = None;
                    this.check_engines(cx);
                })),
        );
        let (here, others): (Vec<_>, Vec<_>) = Engine::ALL
            .into_iter()
            .partition(|engine| self.has_engine(*engine));
        let sections: Vec<_> = here
            .into_iter()
            .map(|engine| self.version_section(engine, cx))
            .collect();
        let others: Vec<_> = others
            .into_iter()
            .map(|engine| self.offer_row(engine, cx))
            .collect();
        let offers = (!others.is_empty()).then(|| {
            ui::section(
                "More engines",
                Some("Each runs its own kind of model file"),
                ui::card(others),
            )
        });
        let folders = self.fold(
            "own-engines",
            "Use engines you have unpacked yourself",
            "",
            cx,
            |this, cx| this.own_engines_card(cx),
        );
        v_flex()
            .gap(px(24.))
            .child(header)
            .children(self.jobs_section(cx))
            .children(sections)
            .children(offers)
            .child(self.remote_section(cx))
            .child(folders)
            .child(ui::note(
                "The app installs engines from their makers' releases on GitHub, in a folder of its own. An update is used from the next start, and the version before is kept.",
            ))
            .into_any_element()
    }

    /// An engine that is not here, in one line.
    fn offer_row(&self, engine: Engine, cx: &Context<Self>) -> AnyElement {
        let about = match engine {
            Engine::Basalt => "The fastest on RTX 50 cards. For .basalt models",
            Engine::Ninfer => "For Qwen3.8 and Qwen3.6 as .ninfer models",
            Engine::NinferAll => "A fork of ninfer that also runs Qwen4 and DeepSeek",
            Engine::LlamaCpp => "Runs on any card, or without one. For .gguf models",
            Engine::Relic => "Qwen4 35B on cards with little memory, such as the RTX 3060",
            Engine::Strata => {
                "Many models from Qwen, Meta, Mistral, DeepSeek and others, also larger than the card"
            }
            Engine::Other => "",
        };
        let latest = &self.engines.known[engine as usize].latest;
        let (about, button) = match latest {
            None => (about.to_string(), None),
            Some(Err(why)) => (why.to_string(), None),
            Some(Ok(release)) => {
                let size =
                    release.archive.bytes + release.more.as_ref().map_or(0, |more| more.bytes);
                let about = format!("{about} · {}", gib(size));
                (about, Some(self.install_button(engine, release, cx)))
            }
        };
        ui::row(engine.name(), Some(about.into()), h_flex().children(button))
    }

    fn install_button(&self, engine: Engine, release: &Release, cx: &Context<Self>) -> Button {
        let version = &release.version;
        let label = match self.config.managed_version(engine) {
            Some(_) => format!("Update to {version}"),
            None => "Install".into(),
        };
        let release = release.clone();
        Button::new(("install", engine as usize))
            .label(label)
            .accessibility_label(format!("Install {} {version}", engine.name()))
            .small()
            .primary()
            .disabled(self.jobs.read(cx).installs(engine))
            .on_click(cx.listener(move |this, _, _, cx| this.install(release.clone(), cx)))
    }

    fn version_section(&self, engine: Engine, cx: &Context<Self>) -> Div {
        let mut rows = vec![self.in_use_row(engine, cx), self.latest_row(engine, cx)];
        if engine == Engine::Basalt {
            rows.extend(self.check_rows(cx));
        }
        ui::section(engine.name(), None, ui::card(rows))
    }

    fn in_use_row(&self, engine: Engine, cx: &Context<Self>) -> AnyElement {
        let current = self.config.managed_version(engine);
        let own_dir = self.config.own_engine_dir(engine);
        let has_own = engines::exe(engine, own_dir).is_file();
        let own_version = self.engines.known[engine as usize].own.as_ref();
        let (title, about) = match current {
            Some(version) => (
                format!("Version {version}"),
                "Installed by the app".to_string(),
            ),
            None if has_own => (
                own_version.map_or("Your own copy".into(), |v| format!("Version {v}")),
                format!("Your own copy in {}", own_dir.display()),
            ),
            None => (
                "Not installed".into(),
                "Let the app install it, or set your own copy's folder below".to_string(),
            ),
        };
        let others = engines::installed(engine)
            .into_iter()
            .filter(|version| Some(version.as_str()) != current)
            .enumerate()
            .map(|(ix, version)| {
                Button::new((engine.folder(), ix))
                    .label(format!("Use {version}"))
                    .accessibility_label(format!("Use {} {version}", engine.name()))
                    .outline()
                    .small()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.use_version(engine, Some(version.clone()), cx)
                    }))
            });
        let own = (current.is_some() && has_own).then(|| {
            Button::new(("use-own", engine as usize))
                .label("Use my own copy")
                .accessibility_label(format!("Use my own copy of {}", engine.name()))
                .outline()
                .small()
                .on_click(cx.listener(move |this, _, _, cx| this.use_version(engine, None, cx)))
        });
        ui::row(
            title,
            Some(about.into()),
            h_flex().gap(px(8.)).children(others).children(own),
        )
    }

    pub(super) fn latest_row(&self, engine: Engine, cx: &Context<Self>) -> AnyElement {
        let release = match &self.engines.known[engine as usize].latest {
            None => return ui::row("Newest version", Some("Asking GitHub…".into()), div()),
            Some(Err(why)) => return ui::row("Newest version", Some(why.clone()), div()),
            Some(Ok(release)) => release,
        };
        let version = &release.version;
        let current = self.config.managed_version(engine);
        let is_installed = engines::installed(engine).contains(version);
        let install = (current != Some(version.as_str()) && !is_installed)
            .then(|| self.install_button(engine, release, cx));
        let about = format!(
            "Released {} · {} to download",
            release.date,
            gib(release.archive.bytes + release.more.as_ref().map_or(0, |more| more.bytes))
        );
        let notes = release.notes.clone();
        ui::row(
            format!("Newest version {version}"),
            Some(about.into()),
            h_flex()
                .gap(px(8.))
                .child(
                    Button::new(("notes", engine as usize))
                        .label("What's new")
                        .accessibility_label(format!("What's new in {}", engine.name()))
                        .outline()
                        .small()
                        .on_click(move |_, _, cx| cx.open_url(&notes)),
                )
                .children(install),
        )
    }

    /// Basalt can tell what this PC lacks.
    fn check_rows(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let exe = engines::exe(Engine::Basalt, &self.config.engine_dir(Engine::Basalt));
        let button = Button::new("check-pc")
            .label("Check")
            .accessibility_label("Check this PC for Basalt")
            .outline()
            .small()
            .disabled(self.engines.checking || !exe.is_file())
            .on_click(cx.listener(|this, _, _, cx| this.check_pc(cx)));
        let about = "Driver, card, cuBLAS, RAM and Python";
        let mut rows = vec![ui::row("Check this PC", Some(about.into()), button)];
        match &self.engines.checks {
            None => {}
            Some(Err(why)) => rows.push(ui::row("The check failed", Some(why.clone()), div())),
            Some(Ok(checks)) => rows.extend(checks.iter().map(|check| {
                let color = match check.status.as_str() {
                    "ok" => ui::color::positive(),
                    "warn" => ui::color::accent(),
                    _ => ui::color::negative(),
                };
                h_flex()
                    .gap(px(10.))
                    .px(px(16.))
                    .py(px(8.))
                    .child(ui::dot(color, check.status == "ok"))
                    .child(ui::description(check.message.clone()).flex_1().min_w_0())
                    .into_any_element()
            })),
        }
        rows
    }
}
