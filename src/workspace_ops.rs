//! The File menu's operations on the open workspace: save, open, new, save
//! as, revert, and the switch they share.

use crate::KovvbojAppState;
#[cfg(feature = "mixer")]
use crate::{load_scene_or_backup, usable_topology};
use std::path::PathBuf;

impl KovvbojAppState {
    /// Save the set; a failure reaches the user as a toast, not only the log.
    pub fn save_workspace(&mut self) {
        let mut failed: Vec<String> = Vec::new();
        if let Ok(mixer) = self.mixer.lock() {
            // Before the first `prepare()` the layer source map is still empty,
            // so every layer would serialise as a placeholder solid colour.
            // Saving then would clobber a good scene with junk — as it does for
            // anyone who launches and quits inside the auto-save interval.
            if let Some(scene) = self.scene_snapshot_if_ready(&mixer) {
                match self.workspace.save_scene(&scene) {
                    Ok(_) => log::info!("[Workspace] scene saved"),
                    Err(e) => {
                        log::warn!("[Workspace] scene save failed: {}", e);
                        failed.push(format!("scene: {e}"));
                    }
                }
            }
        }
        #[cfg(feature = "projection")]
        if self.ready {
            match self.workspace.save_stage(&self.stage) {
                Ok(_) => log::info!("[Workspace] stage saved"),
                Err(e) => {
                    log::warn!("[Workspace] stage save failed: {}", e);
                    failed.push(format!("stage: {e}"));
                }
            }
        }
        if !failed.is_empty() {
            self.pending_notices.push((
                format!(
                    "Could not save to {} — {}",
                    self.workspace.dir.display(),
                    failed.join("; ")
                ),
                rustjay_core::NotificationLevel::Error,
            ));
        }
    }

    /// Point at another workspace directory and reload everything from it.
    ///
    /// The live set is saved first — there is no unsaved-changes dialog, and
    /// the 30-second auto-save means people already trust the app to keep what
    /// they built.
    pub fn open_workspace(&mut self, dir: impl Into<PathBuf>) {
        self.save_workspace();
        self.load_workspace(dir.into());
    }

    /// Start an empty set in `dir`. A directory that already holds a scene is
    /// opened rather than overwritten — New must never eat a set picked by
    /// mistake.
    pub fn new_workspace(&mut self, dir: impl Into<PathBuf>) {
        let dir = dir.into();
        if crate::persistence::Workspace::new(&dir).exists() {
            log::warn!(
                "[Workspace] {} already holds a scene — opening it instead of starting a new set",
                dir.display()
            );
            self.open_workspace(dir);
            return;
        }
        self.save_workspace();
        self.load_workspace(dir);
    }

    /// Save the live set into `dir` and keep working there. The set's own
    /// files (saved chains, groups, library folders) come along; recordings
    /// stay where they were made.
    pub fn save_workspace_as(&mut self, dir: impl Into<PathBuf>) {
        let dir = dir.into();
        if let Err(e) = crate::persistence::copy_show(&self.workspace.dir, &dir) {
            log::warn!("[Workspace] Save As could not copy the set's files: {e}");
            self.pending_notices.push((
                format!(
                    "Saved the scene to {}, but not every saved chain or group came along: {e}",
                    dir.display()
                ),
                rustjay_core::NotificationLevel::Warning,
            ));
        }
        self.workspace = crate::persistence::Workspace::new(dir);
        crate::persistence::push_recent(&self.workspace.dir);
        self.save_workspace();
    }

    /// Throw away everything since the last save.
    pub fn revert_workspace(&mut self) {
        let dir = self.workspace.dir.clone();
        self.load_workspace(dir);
    }

    /// Switch to `dir` without saving what is live.
    ///
    /// ponytail: the stage is only replaced when the new workspace
    /// carries its own — a new set inherits the rig you are already patched
    /// into, which is what you want at a venue.
    fn load_workspace(&mut self, dir: PathBuf) {
        self.workspace = crate::persistence::Workspace::new(dir);
        crate::persistence::push_recent(&self.workspace.dir);
        #[cfg(feature = "mixer")]
        {
            let (mut scene, notice) = load_scene_or_backup(&self.workspace);
            self.pending_notices
                .extend(notice.map(|n| (n, rustjay_core::NotificationLevel::Warning)));
            // A graph this build cannot replay is replaced by the default set,
            // as at startup. Keeping the previous set's live graph would save
            // *that* into this workspace on the next auto-save. The knobs and
            // modulation still apply; the topology is dropped so `prepare`
            // does not warn about it a second time.
            self.pending_new_graph = !scene
                .as_ref()
                .and_then(|s| s.topology.as_ref())
                .is_some_and(usable_topology);
            if let Some(s) = scene.as_mut()
                && self.pending_new_graph
            {
                s.topology = None;
            }
            self.pending_scene = scene;
            self.layer_sources.clear();
            self.undo_stack.clear();
            self.redo_stack.clear();
        }
        // Re-runs `prepare`'s first-frame block against the new directory:
        // stage, favourites, saved layers/chains/groups.
        self.ready = false;
        log::info!("[Workspace] switched to {}", self.workspace.dir.display());
    }
}
