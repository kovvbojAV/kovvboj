//! File → Export for kovvito…: a show folder for kovvito LED boxes, with the
//! looks and lighting outputs ticked here (`crate::kovvito::write_show`).

use crate::KovvbojAppState;
use std::collections::BTreeSet;

/// Whether the window is open, what's unticked (layer uuids and output
/// names, so a new one starts ticked) and the last export's lines. egui's
/// memory holds them: nothing here is worth saving with the set.
#[derive(Clone, Default)]
struct Window {
    open: bool,
    skipped: BTreeSet<String>,
    report: Vec<String>,
}

fn id() -> egui::Id {
    egui::Id::unique("kovvito export")
}

/// The File menu's item.
pub(crate) fn menu_item(ui: &mut egui::Ui) {
    if ui
        .button("Export for kovvito…")
        .on_hover_text("Looks and LED maps for kovvito LED boxes, in one folder")
        .clicked()
    {
        ui.ctx()
            .data_mut(|d| d.get_temp_mut_or_default::<Window>(id()).open = true);
        ui.close();
    }
}

/// The window, while it's open.
pub(crate) fn window(ctx: &egui::Context, app_state: &mut dyn std::any::Any) {
    let mut w: Window = ctx.data(|d| d.get_temp(id())).unwrap_or_default();
    let Some(state) = app_state.downcast_mut::<KovvbojAppState>() else {
        return;
    };
    if !w.open {
        return;
    }
    let mut open = true;
    egui::Window::new("Export for kovvito")
        .open(&mut open)
        .default_width(420.0)
        .vscroll(true)
        .show(ctx, |ui| body(ui, state, &mut w));
    w.open &= open;
    ctx.data_mut(|d| d.insert_temp(id(), w));
}

fn body(ui: &mut egui::Ui, state: &mut KovvbojAppState, w: &mut Window) {
    let layers: Vec<(String, String)> = {
        let mixer = state.mixer.lock().unwrap_or_else(|e| e.into_inner());
        mixer
            .channels
            .iter()
            .filter(|c| {
                let kind = state.layer_sources.get(&c.uuid).map(|s| s.kind);
                kind == Some(crate::sources::SourceKind::Isf)
            })
            .map(|c| (c.uuid.clone(), c.name.clone()))
            .collect()
    };
    let mut tick = |ui: &mut egui::Ui, key: &str, label: &str| {
        let mut on = !w.skipped.contains(key);
        if ui.checkbox(&mut on, label).changed() {
            if on {
                w.skipped.remove(key);
            } else {
                w.skipped.insert(key.to_string());
            }
        }
    };
    ui.label(egui::RichText::new("Looks").strong());
    if layers.is_empty() {
        ui.weak("No ISF shader layers: a look is one");
    }
    for (uuid, name) in &layers {
        tick(ui, uuid, name);
    }
    // LED maps come from lighting outputs, which only a projection build has.
    #[cfg(feature = "projection")]
    let outputs: Vec<String> = state
        .stage
        .lighting_outputs
        .iter()
        .map(|o| o.name.clone())
        .collect();
    #[cfg(not(feature = "projection"))]
    let outputs: Vec<String> = Vec::new();
    if cfg!(feature = "projection") {
        ui.add_space(6.0);
        ui.label(egui::RichText::new("LED maps").strong());
        if outputs.is_empty() {
            ui.weak("No lighting outputs: add one in OUTPUT");
        }
        for name in &outputs {
            tick(ui, &format!("output:{name}"), name);
        }
    }
    ui.add_space(6.0);
    ui.weak("Writes looks/<name>.fs and .json, and <output>.ledmap.json for each output.");
    if ui.button("Export…").clicked()
        && let Some(dir) = rfd::FileDialog::new()
            .set_title("Export for kovvito to")
            .pick_folder()
    {
        let looks: Vec<String> = layers
            .into_iter()
            .map(|(uuid, _)| uuid)
            .filter(|uuid| !w.skipped.contains(uuid))
            .collect();
        #[cfg(feature = "projection")]
        let picked: Vec<usize> = (0..outputs.len())
            .filter(|i| !w.skipped.contains(&format!("output:{}", outputs[*i])))
            .collect();
        let scene = {
            let mixer = state.mixer.lock().unwrap_or_else(|e| e.into_inner());
            state.scene_snapshot_if_ready(&mixer)
        };
        w.report = match scene {
            Some(scene) => {
                let base = crate::scene::topology_base();
                #[cfg(feature = "projection")]
                let maps = Some((&state.stage, picked.as_slice()));
                #[cfg(not(feature = "projection"))]
                let maps = None;
                let mut lines = crate::kovvito::write_show(&scene, maps, &looks, &base, &dir);
                lines.insert(0, format!("Exported to {}", dir.display()));
                lines
            }
            None => vec![
                "The scene isn't ready yet, so nothing was written: try again in a moment".into(),
            ],
        };
        for line in &w.report {
            log::info!("[kovvito] {line}");
        }
    }
    for line in &w.report {
        ui.label(line);
    }
}
