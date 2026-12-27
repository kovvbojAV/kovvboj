//! The File menu's workspace dialogs: new, open, save as, export and import,
//! each run off the render thread, plus naming and revealing a workspace.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What the file the user is picking is for.
#[derive(Copy, Clone)]
pub(super) enum WorkspaceAction {
    New,
    Open,
    SaveAs,
    Export,
}

/// A workspace is a directory, so name it by that directory. A dot-directory
/// (`.kovvboj`) is named for the project folder holding it — the hidden name is
/// the same for every set.
pub(super) fn workspace_label(dir: &std::path::Path) -> String {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("workspace");
    match dir
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
    {
        Some(parent) if name.starts_with('.') => format!("{parent}/{name}"),
        _ => name.to_string(),
    }
}

/// A workspace saved by New or Save As is a `.kovvboj` folder, which the Mac
/// app declares a package, so Finder shows it as one file.
const SHOW_EXT: &str = "kovvboj";

/// Ask for a workspace off the render thread; the result lands in `pending`
/// for the next frame to apply. A modal dialog on the UI thread would freeze
/// the output for as long as it is open. New and Save As ask only for a name
/// and make the folder; Open takes a `.kovvboj` or the `scene.json` inside a
/// workspace folder, since a folder is not a file to an open dialog.
pub(super) fn pick_workspace(
    action: WorkspaceAction,
    title: &str,
    current: &Path,
    pending: &Arc<Mutex<Option<(WorkspaceAction, PathBuf)>>>,
    ctx: &egui::Context,
) {
    let pending = pending.clone();
    let ctx = ctx.clone();
    let title = title.to_string();
    let name = match action {
        WorkspaceAction::SaveAs => set_name(current),
        _ => "Untitled".to_string(),
    };
    std::thread::spawn(move || {
        let dialog = rfd::FileDialog::new()
            .set_title(&title)
            .add_filter("KOVVBOJ workspace", &[SHOW_EXT]);
        let picked = match action {
            WorkspaceAction::Open => dialog
                .add_filter("A workspace's scene.json", &["json"])
                .pick_file()
                .and_then(|p| show_dir(&p)),
            _ => dialog
                .set_file_name(format!("{name}.{SHOW_EXT}"))
                .save_file()
                .map(show_path),
        };
        if let Some(path) = picked {
            if let Ok(mut guard) = pending.lock() {
                *guard = Some((action, path));
            }
            ctx.request_repaint();
        }
    });
}

/// A name typed into the save dialog, as a workspace folder: `.kovvboj` is
/// added unless it is there already. Not every platform's dialog adds it.
fn show_path(path: PathBuf) -> PathBuf {
    if path.extension().is_some_and(|e| e == SHOW_EXT) {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(format!(".{SHOW_EXT}"));
    name.into()
}

/// What Open picked, as a workspace folder: a `.kovvboj` itself, or the
/// folder holding a picked `scene.json`. Any other file is not a workspace,
/// and opening its folder would start saving a set into it.
fn show_dir(path: &Path) -> Option<PathBuf> {
    if path.is_dir() {
        return Some(path.to_path_buf());
    }
    (path.file_name()? == "scene.json").then(|| path.parent().map(Path::to_path_buf))?
}

pub(super) fn reveal_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "Reveal in Finder"
    } else if cfg!(target_os = "windows") {
        "Show in Explorer"
    } else {
        "Open Folder"
    }
}

pub(super) fn reveal(dir: &std::path::Path) {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer"
    } else {
        "xdg-open"
    };
    if let Err(e) = std::process::Command::new(opener).arg(dir).spawn() {
        log::warn!("[Workspace] could not reveal {}: {}", dir.display(), e);
    }
}

/// The set's name — the workspace folder, or the project folder holding it when
/// the workspace is the hidden `.kovvboj` inside one.
pub(super) fn set_name(dir: &std::path::Path) -> String {
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("set");
    if name.starts_with('.') {
        return dir
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("set")
            .to_string();
    }
    name.to_string()
}

/// Ask where to write a bundle. The pack itself waits for the next frame, which
/// has the app state needed to save the live set first.
pub(super) fn export_dialog(
    dir: &std::path::Path,
    pending: &Arc<Mutex<Option<(WorkspaceAction, std::path::PathBuf)>>>,
    ctx: &egui::Context,
) {
    let pending = pending.clone();
    let ctx = ctx.clone();
    let name = format!("{}.kovvbojset", set_name(dir));
    std::thread::spawn(move || {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Export Set")
            .add_filter("KOVVBOJ set", &["kovvbojset"])
            .set_file_name(&name)
            .save_file()
        {
            if let Ok(mut guard) = pending.lock() {
                *guard = Some((WorkspaceAction::Export, path));
            }
            ctx.request_repaint();
        }
    });
}

/// Pack in the background — a set with video in it is gigabytes, and the render
/// thread has frames to draw. The result is only a log line; failure leaves the
/// live set untouched.
#[cfg(feature = "mixer")]
pub(super) fn export_set(
    workspace: std::path::PathBuf,
    out: std::path::PathBuf,
    busy: &Arc<Mutex<Option<String>>>,
    ctx: &egui::Context,
) {
    let busy = busy.clone();
    let ctx = ctx.clone();
    *busy.lock().unwrap_or_else(|e| e.into_inner()) = Some("exporting set…".to_string());
    std::thread::spawn(move || {
        if let Err(e) = crate::persistence::bundle::export(&workspace, &out) {
            log::warn!("[Bundle] export failed: {e}");
        }
        *busy.lock().unwrap_or_else(|e| e.into_inner()) = None;
        ctx.request_repaint();
    });
}

/// Pick a bundle, unpack it beside itself, and queue the result to be opened —
/// an imported set you then have to go and find would be half a feature.
#[cfg(feature = "mixer")]
pub(super) fn import_dialog(
    pending: &Arc<Mutex<Option<(WorkspaceAction, std::path::PathBuf)>>>,
    busy: &Arc<Mutex<Option<String>>>,
    ctx: &egui::Context,
) {
    let pending = pending.clone();
    let busy = busy.clone();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let Some(archive) = rfd::FileDialog::new()
            .set_title("Import Set")
            .add_filter("KOVVBOJ set", &["kovvbojset"])
            .pick_file()
        else {
            return;
        };
        *busy.lock().unwrap_or_else(|e| e.into_inner()) = Some("importing set…".to_string());
        ctx.request_repaint();
        match crate::persistence::bundle::import(&archive) {
            Ok(dir) => {
                if let Ok(mut guard) = pending.lock() {
                    *guard = Some((WorkspaceAction::Open, dir));
                }
            }
            Err(e) => log::warn!("[Bundle] import failed: {e}"),
        }
        *busy.lock().unwrap_or_else(|e| e.into_inner()) = None;
        ctx.request_repaint();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A typed name becomes a `.kovvboj`, a dot in the name included, and
    /// Open takes a workspace or its scene.json, not any file.
    #[test]
    fn a_name_becomes_a_workspace_and_open_takes_only_one() {
        assert_eq!(show_path("/s/Gig".into()), PathBuf::from("/s/Gig.kovvboj"));
        assert_eq!(
            show_path("/s/Gig 2.0".into()),
            PathBuf::from("/s/Gig 2.0.kovvboj")
        );
        assert_eq!(
            show_path("/s/Gig.kovvboj".into()),
            PathBuf::from("/s/Gig.kovvboj")
        );

        let root = std::env::temp_dir().join(format!("kv-show-dir-{}", std::process::id()));
        let show = root.join("Gig.kovvboj");
        std::fs::create_dir_all(&show).unwrap();
        std::fs::write(show.join("scene.json"), "{}").unwrap();
        std::fs::write(root.join("notes.json"), "{}").unwrap();
        assert_eq!(show_dir(&show), Some(show.clone()));
        assert_eq!(show_dir(&show.join("scene.json")), Some(show.clone()));
        assert_eq!(show_dir(&root.join("notes.json")), None);
        let _ = std::fs::remove_dir_all(&root);
    }
}
