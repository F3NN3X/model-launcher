//! Looking for newer versions of the models that are here.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use gpui_kit::{AppContext as _, Context};

use super::Launcher;
use crate::{engine::Engine, hub, origins::Origins, packs::Pack, transfer::Wanted};

/// How long an answer is good for.
const FRESH: Duration = Duration::from_secs(6 * 3600);

pub(super) struct ModelUpdates {
    pub origins: Origins,
    /// By engine and file, the newer versions there are.
    newer: HashMap<(Engine, String), Wanted>,
    asked: Option<Instant>,
}

impl ModelUpdates {
    pub fn load() -> Self {
        Self {
            origins: Origins::load(),
            newer: HashMap::new(),
            asked: None,
        }
    }

    pub fn has_newer(&self, pack: &Pack) -> bool {
        self.newer.contains_key(&(pack.engine, pack.file.clone()))
    }

    /// What to download to replace `pack` with its newer version.
    pub fn update_of(&self, pack: &Pack) -> Option<Wanted> {
        let newer = self.newer.get(&(pack.engine, pack.file.clone()))?;
        Some(newer.in_place_of(&pack.file))
    }

    /// Whether `pack` is known to be another version than `wanted`.
    pub fn differs(&self, pack: &Pack, wanted: &Wanted) -> bool {
        let origin = self.origins.of(pack);
        origin.is_some_and(|o| {
            o.wanted.repo == wanted.repo
                && o.wanted.path == wanted.path
                && !o.wanted.is_same_version(wanted)
        })
    }
}

impl Launcher {
    /// Learn where models came from that were not downloaded by this app.
    pub(super) fn learn_origins(&mut self, engine: Engine, listed: &[Wanted]) {
        let updates = &mut self.model_updates;
        let packs = updates.origins.learn(engine, &self.packs, listed);
        let tables = updates.origins.learn(engine, &self.tables, listed);
        if packs || tables {
            updates.origins.save();
            updates.asked = None;
        }
    }

    pub(super) fn has_model_updates(&self) -> bool {
        let mut packs = self.packs.iter().chain(&self.tables);
        packs.any(|pack| self.model_updates.has_newer(pack))
    }

    /// A model was downloaded: remember from where.
    pub(super) fn on_model_downloaded(
        &mut self,
        engine: Engine,
        wanted: Wanted,
        cx: &mut Context<Self>,
    ) {
        let wanted = Wanted {
            replaces: false,
            ..wanted
        };
        self.model_updates.origins.insert(engine, wanted);
        self.model_updates.origins.save();
        self.model_updates.asked = None;
        self.check_models(cx);
    }

    /// Look for newer versions, unless that was just done.
    pub(super) fn check_models(&mut self, cx: &mut Context<Self>) {
        let updates = &mut self.model_updates;
        if updates.asked.is_some_and(|at| at.elapsed() < FRESH) {
            return;
        }
        let mut repos: HashMap<(Engine, String), Vec<_>> = HashMap::new();
        for pack in self.packs.iter().chain(&self.tables) {
            if let Some(origin) = updates.origins.of(pack) {
                repos
                    .entry((pack.engine, origin.wanted.repo.clone()))
                    .or_default()
                    .push((pack.file.clone(), origin.clone()));
            }
        }
        if repos.is_empty() {
            return;
        }
        updates.asked = Some(Instant::now());
        cx.spawn(async move |this, cx| {
            let (newer, failed) = cx
                .background_spawn(async move {
                    let (mut newer, mut failed) = (HashMap::new(), false);
                    for ((engine, repo), files) in repos {
                        let Ok(listed) = hub::files(engine, &repo) else {
                            failed = true;
                            continue;
                        };
                        newer.extend(files.into_iter().filter_map(|(file, origin)| {
                            Some(((engine, file), origin.newer(&listed)?.clone()))
                        }));
                    }
                    (newer, failed)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.model_updates.newer = newer;
                if failed {
                    // Tried again the next time the page opens.
                    this.model_updates.asked = None;
                }
                cx.notify();
            });
        })
        .detach();
    }
}
