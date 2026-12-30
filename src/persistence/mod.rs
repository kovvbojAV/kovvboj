//! Persistence — `.kovvboj/` workspace layout.
//!
//! - `scene.json`  — channels, decks, effects, modulation, crossfader, sequences
//! - `stage.json`  — surface layout, outputs, warp calibration
//! - `midi.json`   — MIDI controller mappings
//! - `presets/`    — saved deck/channel presets
//!
//! See VARDA_PORT.md Phase 11.

use crate::scene::Scene;
use std::path::{Path, PathBuf};

/// Export/import a whole set as one file.
#[cfg(feature = "mixer")]
pub mod bundle;

/// Workspace loader/saver.
#[derive(Clone)]
pub struct Workspace {
    pub dir: PathBuf,
}

impl Default for Workspace {
    fn default() -> Self {
        default_workspace()
    }
}

impl Workspace {
    pub fn new(dir: impl AsRef<Path>) -> Self {
        Self {
            dir: dir.as_ref().to_path_buf(),
        }
    }

    pub fn scene_path(&self) -> PathBuf {
        self.dir.join("scene.json")
    }

    pub fn stage_path(&self) -> PathBuf {
        self.dir.join("stage.json")
    }

    pub fn ui_path(&self) -> PathBuf {
        self.dir.join("ui.json")
    }

    /// Recording settings. Global, like favourites: the codec and folder belong
    /// to the rig, not to the show.
    pub fn recording_prefs_path(&self) -> PathBuf {
        self.global_root().join("recording.json")
    }

    /// A missing or unreadable file means the defaults.
    pub fn load_recording(&self) -> RecordingPrefs {
        std::fs::read_to_string(self.recording_prefs_path())
            .ok()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default()
    }

    pub fn save_recording(&self, prefs: &RecordingPrefs) -> anyhow::Result<()> {
        let path = self.recording_prefs_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(prefs)?)?;
        Ok(())
    }

    /// Where recordings go when Settings names no folder: beside a `.kovvboj`
    /// show, since Finder shows the show as one file and would hide them
    /// inside it; inside any other set's folder. Never the launch directory.
    pub fn default_recordings(&self) -> PathBuf {
        match self.dir.file_stem() {
            Some(name)
                if self
                    .dir
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("kovvboj")) =>
            {
                let mut folder = name.to_os_string();
                folder.push(" Recordings");
                self.dir.with_file_name(folder)
            }
            _ => self.dir.join("recordings"),
        }
    }

    /// Look into the folder that holds [`Self::default_recordings`]. A show
    /// opened or saved through a panel or Finder grants access to the show
    /// alone; in Documents, Desktop or on a removable drive, macOS asks before
    /// the app may touch the folder beside it, and the asking holds up the
    /// thread that touched it. Called as a show opens, so the prompt comes up
    /// with the dialog and not at the first REC, mid-show.
    ///
    /// ponytail: one directory open per show switch, harmless where nothing
    /// is protected; untestable short of a fresh macOS account.
    pub fn ask_for_recordings_folder(&self) {
        if let Some(parent) = self.default_recordings().parent() {
            let _ = std::fs::read_dir(parent);
        }
    }

    /// A fresh timestamped file for a recording starting now, and the codec to
    /// record it with. Reads the settings from disk, so a change in Settings
    /// applies to the next recording without being plumbed anywhere.
    pub fn next_recording(&self, stem: &str) -> (PathBuf, rustjay_core::RecorderCodec) {
        let prefs = self.load_recording();
        let dir = prefs.folder.unwrap_or_else(|| self.default_recordings());
        std::fs::create_dir_all(&dir).ok();
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let file = format!("{stem}_{ts}.{}", prefs.codec.extension());
        (dir.join(file), prefs.codec)
    }

    /// Load UI preferences, falling back to defaults when absent or unreadable —
    /// a corrupt prefs file must not stop the app opening.
    pub fn load_ui(&self) -> UiPrefs {
        std::fs::read_to_string(self.ui_path())
            .ok()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default()
    }

    pub fn save_ui(&self, prefs: &UiPrefs) -> anyhow::Result<()> {
        self.ensure_dir()?;
        std::fs::write(self.ui_path(), serde_json::to_string_pretty(prefs)?)?;
        Ok(())
    }

    pub fn ensure_dir(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)
    }

    /// Where state that belongs to the rig rather than to one show lives.
    ///
    /// A workspace is a set: its scene and its stage. Saved layers and
    /// favourites are not that — they are building blocks you assemble sets
    /// from, and having them vanish when you open a new set makes them useless.
    /// Same call [`recent_path`] makes for the recent-sets list.
    ///
    /// Falls back to the workspace when there is no home directory, which beats
    /// losing them outright.
    fn global_root(&self) -> PathBuf {
        dirs::data_dir()
            .map(|d| d.join("rustjay"))
            .unwrap_or_else(|| self.dir.clone())
    }

    /// Where saved layers live, one JSON file each so they can be copied
    /// between rigs by hand. Global: a layer you built is a building block, not
    /// a property of the set you happened to build it in.
    pub fn layers_dir(&self) -> PathBuf {
        let global = self.global_root().join("layers");
        // Carry a workspace's layers over the first time this build runs.
        let legacy = self.dir.join("layers");
        if legacy != global && legacy.is_dir() {
            migrate_dir(&legacy, &global);
        }
        global
    }

    /// Starred library entries. Global, for the same reason as [`Self::layers_dir`]:
    /// a star says "I like this shader", not "I like it during this show".
    pub fn favourites_path(&self) -> PathBuf {
        let global = self.global_root().join("favourites.json");
        let legacy = self.dir.join("favourites.json");
        if legacy != global && legacy.is_file() && !global.exists() {
            migrate_file(&legacy, &global);
        }
        global
    }

    /// Library folders and tags ([`crate::library_meta`]). Global, like favourites.
    pub fn library_meta_path(&self) -> PathBuf {
        self.global_root().join("library.json")
    }

    /// Ids of library entries the user starred. A missing or unreadable file
    /// just means none.
    pub fn load_favourites(&self) -> std::collections::HashSet<String> {
        std::fs::read_to_string(self.favourites_path())
            .ok()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default()
    }

    pub fn save_favourites(
        &self,
        favourites: &std::collections::HashSet<String>,
    ) -> anyhow::Result<()> {
        // The favourites file is global now, so it is that parent which has to
        // exist — `ensure_dir` only makes the workspace.
        let path = self.favourites_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Sorted, so the file does not churn between runs for no reason.
        let mut ids: Vec<&String> = favourites.iter().collect();
        ids.sort();
        std::fs::write(path, serde_json::to_string_pretty(&ids)?)?;
        Ok(())
    }

    pub fn folders_path(&self) -> PathBuf {
        self.dir.join("folders.json")
    }

    /// Extra folders the library scans, on top of the bundled shaders and
    /// assets dirs.
    ///
    /// Still per-workspace, unlike favourites and saved layers: a set can carry
    /// the clips for that gig. Worth revisiting — a shader library is usually a
    /// property of the rig, and per-workspace folders mean a new set starts
    /// with an empty library.
    pub fn load_folders(&self) -> Vec<PathBuf> {
        std::fs::read_to_string(self.folders_path())
            .ok()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default()
    }

    pub fn save_folders(&self, folders: &[PathBuf]) -> anyhow::Result<()> {
        self.ensure_dir()?;
        std::fs::write(self.folders_path(), serde_json::to_string_pretty(folders)?)?;
        Ok(())
    }
}

#[cfg(feature = "mixer")]
impl Workspace {
    /// Write a saved layer, returning the file it landed in. The name is
    /// slugified so a layer called "Cam / Blur" cannot escape the directory.
    pub fn save_layer(&self, layer: &crate::scene::SavedLayer) -> anyhow::Result<PathBuf> {
        std::fs::create_dir_all(self.layers_dir())?;
        let slug: String = layer
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect();
        let slug = slug.trim_matches('_').to_string();
        let slug = if slug.is_empty() {
            "layer".to_string()
        } else {
            slug
        };
        let path = self.layers_dir().join(format!("{slug}.json"));
        std::fs::write(&path, serde_json::to_string_pretty(layer)?)?;
        Ok(path)
    }

    /// Write a saved master chain. Same slug rules as a saved layer.
    pub fn save_chain(&self, chain: &crate::scene::SavedChain) -> anyhow::Result<PathBuf> {
        let dir = self.dir.join("chains");
        std::fs::create_dir_all(&dir)?;
        let slug: String = chain
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect();
        let slug = slug.trim_matches('_').to_string();
        let slug = if slug.is_empty() {
            "chain".to_string()
        } else {
            slug
        };
        let path = dir.join(format!("{slug}.json"));
        std::fs::write(&path, serde_json::to_string_pretty(chain)?)?;
        Ok(path)
    }

    /// Write a saved group.
    pub fn save_group(&self, group: &crate::scene::SavedGroup) -> anyhow::Result<PathBuf> {
        let dir = self.dir.join("groups");
        std::fs::create_dir_all(&dir)?;
        let slug: String = group
            .name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect();
        let slug = slug.trim_matches('_').to_string();
        let slug = if slug.is_empty() {
            "group".to_string()
        } else {
            slug
        };
        let path = dir.join(format!("{slug}.json"));
        std::fs::write(&path, serde_json::to_string_pretty(group)?)?;
        Ok(path)
    }

    /// Every saved group on disk, name-sorted.
    pub fn load_groups(&self) -> Vec<crate::scene::SavedGroup> {
        let mut out: Vec<crate::scene::SavedGroup> = std::fs::read_dir(self.dir.join("groups"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().map(|x| x == "json").unwrap_or(false))
            .filter_map(|e| {
                let text = std::fs::read_to_string(e.path()).ok()?;
                match serde_json::from_str(&text) {
                    Ok(g) => Some(g),
                    Err(err) => {
                        log::warn!("[Groups] skipping {}: {err}", e.path().display());
                        None
                    }
                }
            })
            .collect();
        out.sort_by_key(|g| g.name.to_lowercase());
        out
    }

    /// Remove a saved group by name.
    pub fn delete_group(&self, name: &str) -> anyhow::Result<()> {
        for entry in std::fs::read_dir(self.dir.join("groups"))?.flatten() {
            let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
            if let Ok(g) = serde_json::from_str::<crate::scene::SavedGroup>(&text)
                && g.name == name
            {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    /// Every saved master chain on disk, name-sorted.
    pub fn load_chains(&self) -> Vec<crate::scene::SavedChain> {
        let mut out: Vec<crate::scene::SavedChain> = std::fs::read_dir(self.dir.join("chains"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().map(|x| x == "json").unwrap_or(false))
            .filter_map(|e| {
                let text = std::fs::read_to_string(e.path()).ok()?;
                match serde_json::from_str(&text) {
                    Ok(chain) => Some(chain),
                    Err(err) => {
                        log::warn!("[Chains] skipping {}: {err}", e.path().display());
                        None
                    }
                }
            })
            .collect();
        out.sort_by_key(|c| c.name.to_lowercase());
        out
    }

    /// Remove a saved chain by name.
    pub fn delete_chain(&self, name: &str) -> anyhow::Result<()> {
        for entry in std::fs::read_dir(self.dir.join("chains"))?.flatten() {
            let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
            if let Ok(saved) = serde_json::from_str::<crate::scene::SavedChain>(&text)
                && saved.name == name
            {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    /// Every saved layer on disk, name-sorted. Unreadable files are skipped
    /// rather than failing the whole listing.
    pub fn load_layers(&self) -> Vec<crate::scene::SavedLayer> {
        let mut out: Vec<crate::scene::SavedLayer> = std::fs::read_dir(self.layers_dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().map(|x| x == "json").unwrap_or(false))
            .filter_map(|e| {
                let text = std::fs::read_to_string(e.path()).ok()?;
                match serde_json::from_str(&text) {
                    Ok(layer) => Some(layer),
                    Err(err) => {
                        log::warn!("[Layers] skipping {}: {err}", e.path().display());
                        None
                    }
                }
            })
            .collect();
        out.sort_by_key(|l| l.name.to_lowercase());
        out
    }

    /// Remove a saved layer by name, matching how it was written.
    pub fn delete_layer(&self, name: &str) -> anyhow::Result<()> {
        for entry in std::fs::read_dir(self.layers_dir())?.flatten() {
            let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
            if let Ok(saved) = serde_json::from_str::<crate::scene::SavedLayer>(&text)
                && saved.name == name
            {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    pub fn save_scene(&self, scene: &Scene) -> anyhow::Result<()> {
        self.ensure_dir()?;
        let path = self.scene_path();
        write_json(&path, scene)?;
        log::info!("[Workspace] scene saved to {}", path.display());
        Ok(())
    }

    pub fn load_scene(&self) -> anyhow::Result<Scene> {
        let path = self.scene_path();
        let json = std::fs::read_to_string(&path)?;
        let scene: Scene = serde_json::from_str(&json)?;
        log::info!("[Workspace] scene loaded from {}", path.display());
        Ok(scene)
    }

    /// Copy `scene.json` to `scene.json.bak-<unix time>` and return that path.
    ///
    /// For a scene this build is about to replace: the auto-save would
    /// otherwise overwrite the only copy of it thirty seconds after launch.
    pub fn backup_scene(&self) -> std::io::Result<PathBuf> {
        self.backup(&self.scene_path())
    }

    /// Copy a workspace file to `<name>.bak-<unix time>` beside it, never
    /// over an earlier copy: another in the same second gets `-2`, `-3`, ….
    fn backup(&self, path: &Path) -> std::io::Result<PathBuf> {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut src = std::fs::File::open(path)?;
        let mut n = 1;
        loop {
            let suffix = if n == 1 {
                String::new()
            } else {
                format!("-{n}")
            };
            let bak = self.dir.join(format!("{name}.bak-{ts}{suffix}"));
            let mut dst = match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&bak)
            {
                Ok(dst) => dst,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    n += 1;
                    continue;
                }
                Err(e) => return Err(e),
            };
            if let Err(e) = std::io::copy(&mut src, &mut dst).and_then(|_| dst.sync_all()) {
                let _ = std::fs::remove_file(&bak);
                return Err(e);
            }
            log::warn!("[Workspace] kept a copy of {name} at {}", bak.display());
            return Ok(bak);
        }
    }

    #[cfg(feature = "projection")]
    pub fn save_stage(&self, stage: &crate::stage::KovvbojStage) -> anyhow::Result<()> {
        self.ensure_dir()?;
        let path = self.stage_path();
        write_json(&path, stage)?;
        log::info!("[Workspace] stage saved to {}", path.display());
        Ok(())
    }

    #[cfg(feature = "projection")]
    pub fn load_stage(&self) -> anyhow::Result<crate::stage::KovvbojStage> {
        let path = self.stage_path();
        let json = std::fs::read_to_string(&path)?;
        let mut stage: crate::stage::KovvbojStage = serde_json::from_str(&json)?;
        stage.migrate_legacy_segments();
        stage.ensure_builtin_fixture_profiles();
        // The LED map's positions aren't saved, only its path.
        if let Some(led) = stage.led_surface.as_mut() {
            led.load_points();
        }
        log::info!("[Workspace] stage loaded from {}", path.display());
        Ok(stage)
    }

    /// The stage, if there is one that loads, and a notice for the user.
    ///
    /// A `stage.json` that can't be read is copied aside first: the auto-save
    /// writes the live stage over it within a second of the set opening.
    #[cfg(feature = "projection")]
    pub fn load_stage_or_backup(&self) -> (Option<crate::stage::KovvbojStage>, Option<String>) {
        if !self.stage_path().exists() {
            return (None, None);
        }
        match self.load_stage() {
            Ok(stage) => (Some(stage), None),
            Err(e) => {
                log::warn!("[Workspace] failed to load stage: {e}");
                let path = self.stage_path();
                let kept = match self.backup(&path) {
                    Ok(bak) => format!("a copy was kept at {}", bak.display()),
                    Err(b) => format!(
                        "it could NOT be copied aside ({b}): copy it somewhere safe now, \
                         as the next save that can write there replaces it"
                    ),
                };
                let notice = format!(
                    "{} could not be read: {e}. The current stage stays in use; {kept}.",
                    path.display()
                );
                (None, Some(notice))
            }
        }
    }

    pub fn exists(&self) -> bool {
        self.scene_path().exists()
    }
}

/// Write `value` as JSON, unless it wouldn't load back. A non-finite `f32` is
/// written as `null`, which then fails the next load and loses the set (#35).
/// The file is then left as it was, and this save goes beside it as
/// `<name>.unloadable`, so no edit is lost while the caller says why.
fn write_json<T: serde::Serialize + serde::de::DeserializeOwned>(
    path: &Path,
    value: &T,
) -> anyhow::Result<()> {
    let json = serde_json::to_string_pretty(value)?;
    if let Err(e) = serde_json::from_str::<T>(&json) {
        let mut aside = path.as_os_str().to_owned();
        aside.push(".unloadable");
        let aside = PathBuf::from(aside);
        let kept = match write_atomically(&aside, json.as_bytes()) {
            Ok(()) => format!("this save is in {}", aside.display()),
            Err(w) => format!("this save couldn't be kept either ({w})"),
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        anyhow::bail!("it wouldn't load back ({e}): {name} is left as it was, and {kept}");
    }
    Ok(write_atomically(path, json.as_bytes())?)
}

/// Replace `path` with `bytes` so that a crash, a full disk or a folder that
/// refuses new files leaves the old file whole: a temp file beside it is
/// written and synced, then renamed over it. A symlinked file is written
/// through to its target.
fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut tmp = path.clone().into_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let written = std::fs::File::create(&tmp)
        .and_then(|mut f| f.write_all(bytes).and_then(|_| f.sync_all()))
        .and_then(|_| std::fs::rename(&tmp, &path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// Default workspace path: `./.kovvboj/` relative to CWD.
///
/// Falls back to a pre-rename `./.varda/` when it exists and `./.kovvboj/` does
/// not, so workspaces saved before the KOVVBOJ rename keep loading. Saving from
/// a legacy workspace keeps writing to `.varda/` — it is never migrated behind
/// the user's back.
/// Recording settings, shared by every set. See [`Workspace::next_recording`].
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct RecordingPrefs {
    pub codec: rustjay_core::RecorderCodec,
    /// Where recordings go. `None` is [`Workspace::default_recordings`].
    pub folder: Option<PathBuf>,
}

/// UI preferences that outlive a session but are not part of the scene.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct UiPrefs {
    /// Palette preset id — see `rustjay_gui::egui_theme::Palette::PRESETS`.
    pub palette: String,
    /// Width of the library panel.
    #[serde(default = "default_library_width")]
    pub library_width: f32,
    /// Width of the inspector panel.
    #[serde(default = "default_inspector_width")]
    pub inspector_width: f32,
    /// Built-in tabs left open as windows, by `GuiTab` name.
    ///
    /// Stored by name rather than index so adding a tab upstream cannot silently
    /// reopen the wrong window.
    #[serde(default)]
    pub open_windows: Vec<String>,
    /// Whether the Sequencer window is showing.
    #[serde(default)]
    pub sequencer_open: bool,
    /// Whether the inspector panel is showing.
    #[serde(default = "default_true")]
    pub inspector_open: bool,
    /// Whether the library panel is showing.
    #[serde(default = "default_true")]
    pub library_open: bool,
}

fn default_library_width() -> f32 {
    // Wide enough for a name plus both deck buttons and the scroll bar. At 200
    // the second button fell off the edge and could not be clicked. A saved
    // width from an older prefs file still wins — drag the edge if it is tight.
    240.0
}

fn default_inspector_width() -> f32 {
    300.0
}

fn default_true() -> bool {
    true
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            palette: "kovvboj_noir".to_string(),
            library_width: default_library_width(),
            inspector_width: default_inspector_width(),
            open_windows: Vec::new(),
            sequencer_open: false,
            inspector_open: true,
            library_open: true,
        }
    }
}

/// Copy a directory's files into `to`, skipping any that already exist.
///
/// Migration only fills gaps: whatever is already global was written more
/// recently than whatever a workspace is carrying.
fn migrate_dir(from: &Path, to: &Path) {
    if std::fs::create_dir_all(to).is_err() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(from) else {
        return;
    };
    let mut moved = 0usize;
    for e in entries.flatten() {
        let Some(name) = e.path().file_name().map(|n| n.to_owned()) else {
            continue;
        };
        let dst = to.join(&name);
        if dst.exists() {
            continue;
        }
        if std::fs::copy(e.path(), &dst).is_ok() {
            moved += 1;
        }
    }
    if moved > 0 {
        log::info!(
            "[Workspace] carried {moved} file(s) over from {}",
            from.display()
        );
    }
}

/// Copy one file if the destination has none.
fn migrate_file(from: &Path, to: &Path) {
    if let Some(parent) = to.parent()
        && std::fs::create_dir_all(parent).is_ok()
        && std::fs::copy(from, to).is_ok()
    {
        log::info!("[Workspace] carried {} over", from.display());
    }
}

/// The workspace to open when none was chosen.
///
/// A `.kovvboj/` (or pre-rename `.varda/`) in the current directory wins, so a
/// checkout keeps its set. Then the last set opened, so a launch picks up
/// where you left off. Otherwise the platform's app-data directory —
/// `~/Library/Application Support/KOVVBOJ`, `%APPDATA%\KOVVBOJ`,
/// `~/.local/share/KOVVBOJ`: an app launched from Finder or a shortcut starts
/// in `/`, where `./.kovvboj` cannot be written and every save failed.
pub fn default_workspace() -> Workspace {
    if Path::new(".kovvboj").exists() {
        return Workspace::new(".kovvboj");
    }
    // ponytail: read-only compatibility shim. Delete once no `.varda/` remains
    // in the wild; a real migration would have to move presets/ too.
    if Path::new(".varda").exists() {
        return Workspace::new(".varda");
    }
    if let Some(last) = load_recent()
        .into_iter()
        .find(|d| Workspace::new(d).exists())
    {
        return Workspace::new(last);
    }
    match dirs::data_dir() {
        Some(data) => Workspace::new(data.join("KOVVBOJ")),
        None => Workspace::new(".kovvboj"),
    }
}

/// Copy a directory into `to`, leaving out every entry named `skip`, at any
/// depth.
pub(crate) fn copy_dir(from: &Path, to: &Path, skip: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)?.flatten() {
        if entry.file_name() == skip {
            continue;
        }
        let dst = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &dst, skip)?;
        } else {
            std::fs::copy(entry.path(), dst)?;
        }
    }
    Ok(())
}

/// Save As onto another show (#56): move that show aside first, beside it, as
/// `Name (replaced).kovvboj`, then `(replaced 2)`, …, so nothing of it is lost
/// or mixed into the new one. Returns where it went; `None` when `to` holds no
/// show, or is the show being saved.
pub fn set_aside(to: &Path, current: &Path) -> std::io::Result<Option<PathBuf>> {
    let is_show = to.join("scene.json").exists() || to.join("stage.json").exists();
    let paths = to.canonicalize().ok().zip(current.canonicalize().ok());
    if !is_show || paths.as_ref().is_some_and(|(to, current)| to == current) {
        return Ok(None);
    }
    // The open show inside the target would go aside with it.
    if paths.is_some_and(|(to, current)| current.starts_with(to)) {
        let why = "it holds the show that's open";
        return Err(std::io::Error::other(why));
    }
    let stem = to.file_stem().unwrap_or_default().to_string_lossy();
    let ext = to.extension().map(|e| format!(".{}", e.to_string_lossy()));
    let ext = ext.unwrap_or_default();
    let aside = (1..)
        .map(|n| match n {
            1 => to.with_file_name(format!("{stem} (replaced){ext}")),
            n => to.with_file_name(format!("{stem} (replaced {n}){ext}")),
        })
        .find(|p| !p.exists())
        .expect("a free name");
    std::fs::rename(to, &aside)?;
    Ok(Some(aside))
}

/// Save As: carry a workspace's own files into `to`: its saved chains and
/// groups, library folders, an imported set's assets. Recordings stay where
/// they were made, because they can be gigabytes and are takes, not the set.
pub fn copy_show(from: &Path, to: &Path) -> std::io::Result<()> {
    let Ok(from) = from.canonicalize() else {
        return Ok(()); // never saved: nothing to carry
    };
    // The whole target when it's there: the open show reached by another
    // spelling (case, a symlink, another Unicode form) must read as itself, or
    // the copy below opens each file onto itself and truncates it to nothing.
    let to_abs = match (to.canonicalize(), to.parent(), to.file_name()) {
        (Ok(to), ..) => to,
        (_, Some(parent), Some(name)) => parent.canonicalize()?.join(name),
        _ => return Ok(()),
    };
    // ponytail: Save As onto itself, or into a folder inside itself, would
    // copy forever, so it just saves the scene there.
    if to_abs.starts_with(&from) {
        return Ok(());
    }
    copy_dir(&from, to, "recordings")
}

/// A path picked in Open or handed over by Finder, as a workspace folder: a
/// folder itself, or the one holding a picked `scene.json`. Any other file
/// is not a workspace, and opening its folder would start saving a set into
/// it.
pub fn workspace_dir(path: &Path) -> Option<PathBuf> {
    if path.is_dir() {
        return Some(path.to_path_buf());
    }
    (path.file_name()? == "scene.json").then(|| path.parent().map(Path::to_path_buf))?
}

/// Recently opened workspaces, newest first.
///
/// Global rather than per-workspace — a list that vanished when you switched
/// sets would be useless. Lives beside the engine's own config, not in any
/// `.kovvboj/`.
fn recent_path() -> Option<PathBuf> {
    Some(
        dirs::config_dir()?
            .join("rustjay")
            .join("kovvboj-recent.json"),
    )
}

pub fn load_recent() -> Vec<PathBuf> {
    recent_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|j| serde_json::from_str::<Vec<PathBuf>>(&j).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.exists())
        .collect()
}

/// Move `dir` to the front of the list, capped at eight.
fn promote(list: &mut Vec<PathBuf>, dir: &Path) {
    list.retain(|p| p != dir);
    list.insert(0, dir.to_path_buf());
    list.truncate(8);
}

pub fn push_recent(dir: &Path) {
    let Some(path) = recent_path() else { return };
    let mut list = load_recent();
    promote(&mut list, dir);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(&list) {
        let _ = std::fs::write(path, json);
    }
}

pub fn clear_recent() {
    if let Some(path) = recent_path() {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_promotes_and_caps() {
        let mut list = Vec::new();
        for i in 0..10 {
            promote(&mut list, Path::new(&format!("/sets/{i}")));
        }
        assert_eq!(list.len(), 8);
        assert_eq!(list[0], PathBuf::from("/sets/9"));

        // Re-opening an old set moves it up rather than duplicating it.
        promote(&mut list, Path::new("/sets/5"));
        assert_eq!(list[0], PathBuf::from("/sets/5"));
        assert_eq!(list.iter().filter(|p| p.ends_with("5")).count(), 1);
    }

    /// A show's recordings land beside it, where Finder shows them, one folder
    /// per show; a plain or hidden set folder keeps them inside.
    #[test]
    fn a_show_records_beside_itself() {
        let rec = |d: &str| Workspace::new(d).default_recordings();
        assert_eq!(rec("/gigs/Fri.kovvboj"), Path::new("/gigs/Fri Recordings"));
        assert_eq!(rec("/gigs/Sat.KOVVBOJ"), Path::new("/gigs/Sat Recordings"));
        assert_eq!(rec("/gigs/set"), Path::new("/gigs/set/recordings"));
        assert_eq!(
            rec("/gigs/.kovvboj"),
            Path::new("/gigs/.kovvboj/recordings")
        );
    }

    /// Open and Finder take a workspace or its scene.json, not any file.
    #[test]
    fn open_takes_a_workspace_not_any_file() {
        let root = std::env::temp_dir().join(format!("kv-show-dir-{}", std::process::id()));
        let show = root.join("Gig.kovvboj");
        std::fs::create_dir_all(&show).unwrap();
        std::fs::write(show.join("scene.json"), "{}").unwrap();
        std::fs::write(root.join("notes.json"), "{}").unwrap();
        assert_eq!(workspace_dir(&show), Some(show.clone()));
        assert_eq!(workspace_dir(&show.join("scene.json")), Some(show.clone()));
        assert_eq!(workspace_dir(&root.join("notes.json")), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Save As onto another show moves that show aside, beside it, instead
    /// of writing over it (#56).
    #[test]
    fn save_as_onto_another_show_keeps_it_aside() {
        let root = std::env::temp_dir().join(format!("kv-set-aside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let show = |name: &str, scene: &str| {
            let dir = root.join(name);
            std::fs::create_dir_all(dir.join("chains")).unwrap();
            std::fs::write(dir.join("scene.json"), scene).unwrap();
            dir
        };
        let mine = show("Mine.kovvboj", "mine");
        let theirs = show("Gig.kovvboj", "theirs");
        let aside = set_aside(&theirs, &mine).unwrap().expect("set aside");
        assert_eq!(aside, root.join("Gig (replaced).kovvboj"));
        let kept = std::fs::read_to_string(aside.join("scene.json")).unwrap();
        assert_eq!(kept, "theirs", "the other show was lost");
        assert!(!theirs.exists(), "the new show would mix into the old");

        show("Gig.kovvboj", "theirs again");
        let again = set_aside(&theirs, &mine).unwrap().expect("set aside");
        assert_eq!(again, root.join("Gig (replaced 2).kovvboj"));
        assert_eq!(set_aside(&mine, &mine).unwrap(), None, "saving onto itself");
        assert_eq!(set_aside(&root.join("Empty.kovvboj"), &mine).unwrap(), None);

        // A folder with a stage but no scene is a show too (#56's own sketch).
        let staged = root.join("Rig.kovvboj");
        std::fs::create_dir_all(&staged).unwrap();
        std::fs::write(staged.join("stage.json"), "theirs").unwrap();
        assert!(
            set_aside(&staged, &mine).unwrap().is_some(),
            "a stage was written over"
        );
        // The open show inside the target would be moved with it: refused.
        let outer = show("Outer.kovvboj", "outer");
        let inner = show("Outer.kovvboj/Inner.kovvboj", "inner");
        assert!(
            set_aside(&outer, &inner).is_err(),
            "the open show went aside"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Save As onto the open show reached by another path (a symlink here; a
    /// different case or Unicode form on macOS) copies nothing onto itself:
    /// that truncated every file in the show to nothing.
    #[cfg(unix)]
    #[test]
    fn save_as_onto_the_open_show_by_another_path_keeps_its_files() {
        let root = std::env::temp_dir().join(format!("kv-self-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let show = root.join("Gig.kovvboj");
        std::fs::create_dir_all(show.join("chains")).unwrap();
        std::fs::write(show.join("chains/glow.json"), "glow").unwrap();
        let link = root.join("Link.kovvboj");
        std::os::unix::fs::symlink(&show, &link).unwrap();
        copy_show(&show, &link).unwrap();
        let kept = std::fs::read_to_string(show.join("chains/glow.json")).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(kept, "glow", "the show's files were truncated");
    }

    /// Save As makes a whole set: the saved chains come along, the
    /// recordings stay, and saving into a folder inside the set doesn't copy
    /// forever.
    #[test]
    fn save_as_carries_the_set_but_not_its_recordings() {
        let root = std::env::temp_dir().join(format!("kv-copy-show-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let from = root.join("Old.kovvboj");
        for f in ["scene.json", "chains/glow.json", "recordings/take.mov"] {
            let path = from.join(f);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        }

        let to = root.join("New.kovvboj");
        copy_show(&from, &to).unwrap();
        assert!(to.join("chains/glow.json").is_file(), "chains come along");
        assert!(!to.join("recordings").exists(), "recordings stay behind");

        let inside = from.join("Inner.kovvboj");
        copy_show(&from, &inside).unwrap();
        assert!(!inside.exists(), "nothing copied into itself");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(all(test, feature = "projection"))]
mod stage_tests {
    use super::*;

    fn fresh(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kv-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn copies(dir: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.to_string_lossy().contains("stage.json.bak-"))
            .collect()
    }

    /// What a 0.3.2 build writes after `inf` is typed into a nudge (#35): the
    /// offset is saved as null, which no longer loads.
    fn unreadable() -> String {
        let mut v = serde_json::to_value(crate::stage::KovvbojStage::default()).unwrap();
        v["spatial"]["projectors"]["Projector"] = serde_json::json!({"offset": [null, 0.0, 0.0]});
        serde_json::to_string_pretty(&v).unwrap()
    }

    /// The bug (#33): a `stage.json` that no longer parsed was only logged,
    /// and the first auto-save wrote the live stage over it. Now it is copied
    /// aside first and the notice says where.
    #[test]
    fn an_unreadable_stage_is_kept_before_the_auto_save_replaces_it() {
        let dir = fresh("stage-bak");
        let ws = Workspace::new(&dir);

        // Nothing there: nothing to say, nothing copied.
        let (stage, notice) = ws.load_stage_or_backup();
        assert!(stage.is_none() && notice.is_none());

        std::fs::write(ws.stage_path(), unreadable()).unwrap();
        let (stage, notice) = ws.load_stage_or_backup();
        assert!(stage.is_none());
        let kept = copies(&dir);
        assert_eq!(kept.len(), 1, "one copy: {kept:?}");
        let notice = notice.expect("a notice");
        assert!(notice.contains(&kept[0].display().to_string()), "{notice}");

        // The auto-save then writes the live stage; the copy keeps the user's.
        ws.save_stage(&crate::stage::KovvbojStage::default())
            .unwrap();
        assert_eq!(std::fs::read_to_string(&kept[0]).unwrap(), unreadable());

        // A stage that loads is left alone: no copy, no notice.
        std::fs::remove_file(&kept[0]).unwrap();
        let (stage, notice) = ws.load_stage_or_backup();
        assert!(stage.is_some() && notice.is_none());
        assert!(copies(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A copy never replaces an earlier one, even within the same second.
    #[test]
    fn a_copy_never_replaces_an_earlier_one() {
        let dir = fresh("stage-bak-same-second");
        let ws = Workspace::new(&dir);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        for t in [now, now + 1] {
            std::fs::write(dir.join(format!("stage.json.bak-{t}")), "earlier").unwrap();
        }
        std::fs::write(ws.stage_path(), unreadable()).unwrap();
        let (_, notice) = ws.load_stage_or_backup();
        assert!(notice.expect("a notice").contains("a copy was kept"));
        for t in [now, now + 1] {
            let earlier = dir.join(format!("stage.json.bak-{t}"));
            assert_eq!(std::fs::read_to_string(earlier).unwrap(), "earlier");
        }
        let fresh_copies = copies(&dir)
            .into_iter()
            .filter(|p| std::fs::read_to_string(p).unwrap() == unreadable())
            .count();
        assert_eq!(fresh_copies, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A folder that takes edits but no new files can't hold a copy. The save
    /// that follows must then fail rather than write over the only one.
    #[cfg(unix)]
    #[test]
    fn an_uncopyable_stage_is_never_written_over() {
        use std::os::unix::fs::PermissionsExt;
        let dir = fresh("stage-locked");
        let ws = Workspace::new(&dir);
        std::fs::write(ws.stage_path(), unreadable()).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        let unlock = || std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755));
        // Root ignores the folder's mode: nothing to prove there.
        if std::fs::write(dir.join("probe"), "").is_ok() {
            unlock().unwrap();
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let (_, notice) = ws.load_stage_or_backup();
        let saved = ws.save_stage(&crate::stage::KovvbojStage::default());
        unlock().unwrap();
        assert!(notice.expect("a notice").contains("could NOT"));
        assert!(saved.is_err(), "the save must fail, not truncate the file");
        assert_eq!(
            std::fs::read_to_string(ws.stage_path()).unwrap(),
            unreadable()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The bug (#35): `inf` typed into a nudge was saved as `null`, which
    /// doesn't load, so the next launch lost the stage. A save that wouldn't
    /// load back now fails and keeps the last good file.
    #[test]
    fn a_save_that_would_not_load_keeps_the_last_good_file() {
        let dir = fresh("stage-inf");
        let ws = Workspace::new(&dir);
        let mut stage = crate::stage::KovvbojStage::default();
        ws.save_stage(&stage).unwrap();
        let good = std::fs::read_to_string(ws.stage_path()).unwrap();
        let nudge = stage.spatial.projectors.entry("P".into()).or_default();
        nudge.offset[0] = f32::INFINITY;
        stage.canvas_size = [1234, 567]; // an edit since, which must not be lost
        let saved = ws.save_stage(&stage);
        assert!(saved.is_err(), "a stage that won't load back isn't saved");
        assert_eq!(std::fs::read_to_string(ws.stage_path()).unwrap(), good);
        assert!(ws.load_stage().is_ok());
        // This save is kept beside it, and the notice says where.
        let aside = dir.join("stage.json.unloadable");
        let notice = saved.unwrap_err().to_string();
        assert!(notice.contains(&aside.display().to_string()), "{notice}");
        assert!(std::fs::read_to_string(aside).unwrap().contains("1234"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The bug (#34): 0.3.0 stopped writing an LED surface's `enabled`,
    /// which 0.2.1 requires, so 0.2.1 couldn't read a newer stage and wrote
    /// its default over it. Parsed here with 0.2.1's own shape.
    #[test]
    fn an_led_surface_still_loads_on_0_2_1() {
        #[derive(serde::Deserialize)]
        #[allow(dead_code)]
        struct LedSurface021 {
            path: String,
            quad: [[f32; 2]; 4],
            enabled: bool,
            #[serde(default)]
            priority: u8,
        }
        let stage = crate::stage::KovvbojStage {
            led_surface: Some(crate::stage::LedSurface {
                path: "ledmap.json".into(),
                quad: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                enabled: false,
                priority: 100,
                points: Vec::new(),
            }),
            ..Default::default()
        };
        let json = serde_json::to_value(&stage).unwrap();
        let read = serde_json::from_value::<LedSurface021>(json["led_surface"].clone());
        assert!(read.is_ok(), "0.2.1 reads it: {:?}", read.err());
    }

    /// Between opening a set and the frame that reads it, a save must not
    /// write the previous set's stage into the new folder.
    #[test]
    fn a_save_before_the_set_is_read_leaves_its_stage_alone() {
        let dir = fresh("stage-unread");
        std::fs::write(dir.join("stage.json"), "theirs").unwrap();
        let mut state = crate::KovvbojAppState {
            workspace: Workspace::new(&dir),
            ready: false,
            ..Default::default()
        };
        state.save_workspace();
        assert_eq!(
            std::fs::read_to_string(dir.join("stage.json")).unwrap(),
            "theirs"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod global_state_tests {
    use super::*;

    /// The bug: opening a new set lost every saved layer and every star,
    /// because both were stored in the workspace. They are building blocks you
    /// assemble sets from, so they belong to the rig.
    #[test]
    fn layers_and_favourites_are_not_stored_per_workspace() {
        // Only meaningful where a home directory exists — which is every real
        // machine. Without one the fallback is the workspace, deliberately.
        let Some(_) = dirs::data_dir() else { return };
        let ws = std::env::temp_dir().join(format!("kv-global-{}", std::process::id()));
        let w = Workspace::new(&ws);
        assert!(
            !w.favourites_path().starts_with(&ws),
            "favourites must not live in the workspace: {}",
            w.favourites_path().display()
        );
        assert!(
            !w.layers_dir().starts_with(&ws),
            "saved layers must not live in the workspace: {}",
            w.layers_dir().display()
        );
        // The scene is the show, and stays with it.
        assert!(
            w.scene_path().starts_with(&ws),
            "the scene is per-workspace"
        );
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn a_workspace_file_is_carried_over_but_never_clobbers() {
        let base = std::env::temp_dir().join(format!("kv-mig-{}", std::process::id()));
        let from = base.join("from");
        let to = base.join("to");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("a.json"), "old").unwrap();
        std::fs::write(from.join("b.json"), "carried").unwrap();
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(to.join("a.json"), "mine").unwrap();

        migrate_dir(&from, &to);
        assert_eq!(
            std::fs::read_to_string(to.join("a.json")).unwrap(),
            "mine",
            "an existing global file wins"
        );
        assert_eq!(
            std::fs::read_to_string(to.join("b.json")).unwrap(),
            "carried",
            "a missing one is carried over"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
