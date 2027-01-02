//! File → Export for kovvito…: a show folder for kovvito LED boxes, with the
//! looks and lighting outputs ticked here (`crate::kovvito::write_show`), or
//! the same sent straight to a box (`crate::kovvito::send`).

use crate::KovvbojAppState;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, atomic::AtomicBool, atomic::Ordering};

/// Whether the window is open, what's unticked (layer uuids and output
/// names, so a new one starts ticked), the box to send to and the output
/// whose map goes with it, and the last export's or send's lines (a send
/// runs on its own thread). egui's memory holds them: nothing here is worth
/// saving with the set.
#[derive(Clone, Default)]
struct Window {
    open: bool,
    skipped: BTreeSet<String>,
    address: String,
    map: Option<String>,
    report: Arc<Mutex<Vec<String>>>,
    sending: Arc<AtomicBool>,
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
    let looks: Vec<String> = layers
        .into_iter()
        .map(|(uuid, _)| uuid)
        .filter(|uuid| !w.skipped.contains(uuid))
        .collect();
    ui.add_space(6.0);
    ui.weak("Writes looks/<name>.fs and .json, and <output>.ledmap.json for each output.");
    if ui.button("Export…").clicked()
        && let Some(dir) = rfd::FileDialog::new()
            .set_title("Export for kovvito to")
            .pick_folder()
    {
        #[cfg(feature = "projection")]
        let picked: Vec<usize> = (0..outputs.len())
            .filter(|i| !w.skipped.contains(&format!("output:{}", outputs[*i])))
            .collect();
        #[cfg(feature = "projection")]
        let beam = beam(state);
        #[cfg(feature = "projection")]
        let maps = Some((&state.stage, picked.as_slice(), beam.as_ref()));
        #[cfg(not(feature = "projection"))]
        let maps = None;
        let lines = match snapshot(state) {
            Some(scene) => {
                let base = crate::scene::topology_base();
                let mut lines = crate::kovvito::write_show(&scene, maps, &looks, &base, &dir);
                lines.insert(0, format!("Exported to {}", dir.display()));
                lines
            }
            None => vec![
                "The scene isn't ready yet, so nothing was written: try again in a moment".into(),
            ],
        };
        report(w, lines);
    }

    ui.add_space(6.0);
    ui.label(egui::RichText::new("Send to a box").strong());
    ui.horizontal(|ui| {
        ui.label("Box");
        ui.add(
            egui::TextEdit::singleline(&mut w.address)
                .hint_text("kovvito-b.<tailnet>.ts.net")
                .desired_width(f32::INFINITY),
        );
    });
    if cfg!(feature = "projection") {
        egui::ComboBox::from_label("Map for this box")
            .selected_text(w.map.as_deref().unwrap_or("None"))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut w.map, None, "None");
                for name in &outputs {
                    ui.selectable_value(&mut w.map, Some(name.clone()), name);
                }
            });
    }
    let sending = w.sending.load(Ordering::Relaxed);
    let ready = !sending && !w.address.trim().is_empty();
    let send = ui
        .add_enabled(
            ready,
            egui::Button::new(if sending { "Sending…" } else { "Send" }),
        )
        .on_hover_text("Upload the ticked looks, and the map, over the box's API (Tailscale)");
    if send.clicked()
        && let Some(scene) = snapshot(state)
    {
        #[cfg(feature = "projection")]
        let map = w.map.as_ref().and_then(|name| {
            let i = state
                .stage
                .lighting_outputs
                .iter()
                .position(|o| &o.name == name)?;
            Some((state.stage.clone(), i, beam(state)))
        });
        #[cfg(not(feature = "projection"))]
        let map: Option<Picked> = None;
        let (address, done, busy) = (w.address.clone(), w.report.clone(), w.sending.clone());
        let ctx = ui.ctx().clone();
        busy.store(true, Ordering::Relaxed);
        std::thread::spawn(move || {
            let lines = send_show(&scene, map, &looks, &address);
            for line in &lines {
                log::info!("[kovvito] {line}");
            }
            *done.lock().unwrap_or_else(|e| e.into_inner()) = lines;
            busy.store(false, Ordering::Relaxed);
            ctx.request_repaint();
        });
    }
    for line in w.report.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        ui.label(line);
    }
}

fn snapshot(state: &KovvbojAppState) -> Option<crate::scene::Scene> {
    let mixer = state.mixer.lock().unwrap_or_else(|e| e.into_inner());
    state.scene_snapshot_if_ready(&mixer)
}

fn report(w: &Window, lines: Vec<String>) {
    for line in &lines {
        log::info!("[kovvito] {line}");
    }
    *w.report.lock().unwrap_or_else(|e| e.into_inner()) = lines;
}

/// Where the running rig's one lit projector throws, when projectors light
/// the rig (`crate::kovvito::Beam`); `None` otherwise.
#[cfg(feature = "projection")]
#[cfg_attr(not(feature = "spatial"), allow(unused_variables))]
fn beam(state: &KovvbojAppState) -> Option<Result<crate::kovvito::Beam, String>> {
    #[cfg(feature = "spatial")]
    if state.stage.spatial.source == crate::stage::SpatialSource::Projectors {
        return Some(state.spatial.beam(&state.stage));
    }
    None
}

/// The stage, the output whose map goes to the box, and its rig's beam.
type Picked = (
    crate::stage::KovvbojStage,
    usize,
    Option<Result<crate::kovvito::Beam, String>>,
);

/// Write the show into a folder of its own, then send it to the box.
fn send_show(
    scene: &crate::scene::Scene,
    map: Option<Picked>,
    looks: &[String],
    address: &str,
) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("kovvboj-kovvito-send-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let base = crate::scene::topology_base();
    let maps = map
        .as_ref()
        .map(|(stage, i, beam)| (stage, std::slice::from_ref(i), beam.as_ref()));
    let mut lines = crate::kovvito::write_show(scene, maps, looks, &base, &dir);
    let protocol =
        map.as_ref().and_then(
            |(stage, i, _)| match stage.lighting_outputs[*i].output_type {
                crate::stage::OutputType::Sacn => Some("sacn"),
                crate::stage::OutputType::ArtNet => Some("artnet"),
                _ => None,
            },
        );
    lines.push(format!("Sending to {address}"));
    lines.extend(crate::kovvito::send(address, &dir, protocol));
    let _ = std::fs::remove_dir_all(&dir);
    lines
}
