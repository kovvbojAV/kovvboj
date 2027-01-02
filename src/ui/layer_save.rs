//! The inspector's row for keeping a layer: save it to the library, or export
//! an ISF layer as a look for a kovvito LED box (`crate::kovvito`).

use crate::KovvbojAppState;

/// Save to library, and Export look for an ISF layer.
pub(crate) fn row(ui: &mut egui::Ui, state: &mut KovvbojAppState, layer: &str) {
    let name = {
        let mixer = state.mixer.lock().unwrap_or_else(|e| e.into_inner());
        mixer
            .channels
            .iter()
            .find(|c| c.uuid == layer)
            .map(|c| c.name.clone())
    };
    let Some(name) = name else {
        return;
    };
    ui.horizontal(|ui| {
        if ui
            .add(egui::Button::new("Save to library"))
            .on_hover_text("Keep this layer, chain and all, to reuse later")
            .clicked()
        {
            state.pending_layer_save = Some((layer.to_string(), name.clone()));
        }
        let known = state.saved_layers.iter().any(|s| s.name == name);
        if known {
            ui.label(
                egui::RichText::new("saved")
                    .size(10.0)
                    .color(rustjay_gui::egui_theme::colors::ink_4()),
            )
            .on_hover_text("A saved layer of this name will be replaced");
        }
        let isf = state
            .layer_sources
            .get(layer)
            .is_some_and(|s| s.kind == crate::sources::SourceKind::Isf);
        if isf && ui
            .button("Export look…")
            .on_hover_text(
                "Write this shader, its values and its modulation as a look for a kovvito LED box",
            )
            .clicked()
            && let Some(dir) = rfd::FileDialog::new()
                .set_title("Export look to")
                .pick_folder()
        {
            state.pending_look_export = Some((layer.to_string(), Some(dir)));
        }
    });
    ui.separator();
}
