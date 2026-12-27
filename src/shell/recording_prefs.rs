//! Settings → Recording: the codec, and the folder every recording goes to.

use crate::persistence::RecordingPrefs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// `default_folder` is where recordings go while no folder is chosen. A chosen
/// folder arrives through `pending`, since the dialog runs off the render thread.
pub(super) fn recording_settings(
    ui: &mut egui::Ui,
    prefs: &mut RecordingPrefs,
    pending: &Arc<Mutex<Option<PathBuf>>>,
    default_folder: &str,
) {
    ui.label(egui::RichText::new("Recording").strong());
    egui::ComboBox::from_label("Codec")
        .selected_text(prefs.codec.label())
        .show_ui(ui, |ui| {
            for c in rustjay_core::RecorderCodec::ALL {
                ui.selectable_value(&mut prefs.codec, c, c.label());
            }
        });
    let folder = match &prefs.folder {
        Some(dir) => dir.display().to_string(),
        None => default_folder.to_string(),
    };
    // Truncated on its own line: a long path in a horizontal row
    // would widen the whole window.
    ui.add(egui::Label::new(format!("Folder: {folder}")).truncate())
        .on_hover_text(&folder);
    ui.horizontal(|ui| {
        if ui.button("Choose folder…").clicked() {
            let pending = pending.clone();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    if let Ok(mut g) = pending.lock() {
                        *g = Some(dir);
                    }
                    ctx.request_repaint();
                }
            });
        }
        if prefs.folder.is_some() && ui.button("Use the default folder").clicked() {
            prefs.folder = None;
        }
    });
    ui.label(egui::RichText::new("Applies to every set, from the next recording.").weak());
}
