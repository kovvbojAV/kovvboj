//! STAGE's 3D layer: the rig list, the camera on it, and its inspector.

use super::*;

/// STAGE's 3D layer: the rig's fixtures on the left, a camera on it in the
/// canvas. Drag to orbit, scroll to zoom, double-click to reset.
pub(super) fn draw_spatial_layer(
    ui: &mut egui::Ui,
    state: &mut KovvbojAppState,
    path: &mut Option<String>,
    list_rect: egui::Rect,
    canvas_area: egui::Rect,
) {
    ui.scope_builder(egui::UiBuilder::new().max_rect(list_rect), |ui| {
        ui.vertical(|ui| {
            ui.set_width(list_rect.width());
            ui.label(egui::RichText::new("Rig").strong());
            ui.separator();
            let path = path.get_or_insert_with(|| state.stage.spatial.model_path.clone());
            ui.add(
                egui::TextEdit::singleline(path)
                    .hint_text("rig.gltf")
                    .desired_width(f32::INFINITY),
            )
            .on_hover_text(
                "A glTF whose LED_* nodes are the fixtures, and whose SURFACE_<name> \
                 meshes show the STAGE surface called <name>",
            );
            ui.horizontal(|ui| {
                if ui.button("Browse…").clicked()
                    && let Some(picked) = rfd::FileDialog::new()
                        .add_filter("glTF", &["gltf", "glb"])
                        .pick_file()
                {
                    *path = picked.display().to_string();
                }
                if ui.button("Load").clicked() {
                    state.stage.spatial.model_path = path.trim().to_string();
                    state.save_workspace();
                }
            });
            if let Some(error) = &state.spatial.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            for name in &state.spatial.surfaces {
                let text = egui::RichText::new(format!("Surface {name}")).size(11.0);
                match state.stage.surfaces.iter().find(|s| &s.name == name) {
                    Some(s) => {
                        ui.label(text).on_hover_text(format!("Shows {}", s.source.label()));
                    }
                    None => {
                        ui.label(text.weak()).on_hover_text(format!(
                            "Blank: no STAGE surface is called {name}"
                        ));
                    }
                }
            }
            for name in &state.spatial.projectors {
                let text = egui::RichText::new(format!("Projector {name}")).size(11.0);
                let stage_projector = state.stage.projectors.iter().find(|p| &p.name == name);
                match stage_projector {
                    Some(p) if p.enabled => {
                        ui.label(text).on_hover_text(format!(
                            "Throws what the STAGE projector {name} shows; nudge it in the inspector"
                        ));
                    }
                    Some(_) => {
                        ui.label(text.weak())
                            .on_hover_text(format!("Dark: the STAGE projector {name} is off"));
                    }
                    None => {
                        ui.label(text.weak()).on_hover_text(format!(
                            "Dark: no STAGE projector is called {name}"
                        ));
                    }
                }
            }
            let rows = &state.spatial.fixtures;
            if !rows.is_empty() {
                let pixels: usize = rows.iter().map(|r| r.pixels).sum();
                let sender = state.stage.lighting_outputs.iter().find(|o| o.spatial.is_some());
                let sent = match sender {
                    Some(o) => format!("sent by {}", o.name),
                    None => "not sent · add it to a lighting output in OUTPUT".to_string(),
                };
                ui.label(
                    egui::RichText::new(format!("{} fixtures · {pixels} pixels · {sent}", rows.len()))
                        .size(11.0)
                        .weak(),
                );
                egui::ScrollArea::vertical().id_salt("rig_fixtures").show(ui, |ui| {
                    for r in rows {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} · {} px · U{} ch{}",
                                r.name, r.pixels, r.universe, r.channel
                            ))
                            .size(11.0),
                        );
                    }
                });
            }
        });
    });

    let aspect = crate::spatial::VIEW_ASPECT;
    let mut size = egui::vec2(canvas_area.width(), canvas_area.width() / aspect);
    if size.y > canvas_area.height() {
        size = egui::vec2(canvas_area.height() * aspect, canvas_area.height());
    }
    let rect = egui::Rect::from_center_size(canvas_area.center(), size);
    let resp = ui.allocate_rect(rect, egui::Sense::click_and_drag());
    ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
    // On screen: the rig runs while this is fresh. See `spatial::in_use`.
    state.spatial.view_seen = Some(std::time::Instant::now());
    let bypassed = state.stage.spatial.bypass;
    match state.spatial.view_id {
        Some(id) if state.spatial.is_loaded() && !bypassed => {
            ui.painter().image(
                id,
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
            // A live view: it moves with the show, not only with input.
            ui.ctx().request_repaint();
        }
        _ => {
            let text = if bypassed {
                "Bypassed"
            } else if state.spatial.is_loaded() {
                "Starting the 3D view…"
            } else {
                "Load a glTF rig to see it here"
            };
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(14.0),
                ui.visuals().weak_text_color(),
            );
        }
    }
    let camera = &mut state.stage.spatial.camera;
    if resp.dragged() {
        let d = resp.drag_delta();
        camera.yaw -= d.x * 0.01;
        camera.pitch = (camera.pitch + d.y * 0.01).clamp(-1.4, 1.4);
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            camera.distance = (camera.distance * (-scroll * 0.002).exp()).clamp(0.5, 200.0);
        }
    }
    if resp.double_clicked() {
        *camera = crate::stage::OrbitCamera::default();
    }
    resp.on_hover_text("Drag to orbit · scroll to zoom · double-click to reset");
}

/// The 3D layer's inspector: what the rig samples, and its pixel marks.
pub(super) fn draw_spatial_inspector(ui: &mut egui::Ui, state: &mut KovvbojAppState) {
    use crate::stage::SpatialSource;
    let layers: Vec<(String, String)> = state
        .mixer
        .try_lock()
        .map(|m| {
            m.channels
                .iter()
                .map(|c| (c.uuid.clone(), c.name.clone()))
                .collect()
        })
        .unwrap_or_default();
    let surfaces: Vec<(String, String)> = state
        .stage
        .surfaces
        .iter()
        .map(|s| (s.uuid.clone(), s.name.clone()))
        .collect();
    let projectors: Vec<String> = state
        .stage
        .projectors
        .iter()
        .map(|p| p.name.clone())
        .collect();
    // A choice is a source plus, for one projector, its name.
    let name = |(source, one): &(SpatialSource, Option<String>)| match source {
        SpatialSource::Master => "Master".to_string(),
        SpatialSource::Deck(0) => "Deck A".to_string(),
        SpatialSource::Deck(_) => "Deck B".to_string(),
        SpatialSource::Layer(uuid) => layers
            .iter()
            .find(|(id, _)| id == uuid)
            .map(|(_, n)| n.clone())
            .unwrap_or_else(|| "a layer that is gone".to_string()),
        SpatialSource::Surface(uuid) => surfaces
            .iter()
            .find(|(id, _)| id == uuid)
            .map(|(_, n)| format!("Surface {n}"))
            .unwrap_or_else(|| "a surface that is gone".to_string()),
        SpatialSource::Projectors => match one {
            None => "All projectors".to_string(),
            Some(n) if projectors.contains(n) => format!("Projector {n}"),
            Some(n) => format!("Projector {n} (gone)"),
        },
    };
    let config = &mut state.stage.spatial;
    let mut dirty = false;
    ui.horizontal(|ui| {
        let label = ui.label("Source");
        let current = (config.source.clone(), config.projector.clone());
        egui::ComboBox::from_id_salt("spatial_source")
            .selected_text(name(&current))
            .show_ui(ui, |ui| {
                let choices = [
                    SpatialSource::Master,
                    SpatialSource::Deck(0),
                    SpatialSource::Deck(1),
                ]
                .into_iter()
                .chain(
                    layers
                        .iter()
                        .map(|(uuid, _)| SpatialSource::Layer(uuid.clone())),
                )
                .chain(
                    surfaces
                        .iter()
                        .map(|(uuid, _)| SpatialSource::Surface(uuid.clone())),
                )
                // OUTPUT's projectors, one at a time or all together: the one
                // chosen is the only one in the scene.
                .map(|source| (source, None))
                .chain(
                    projectors
                        .iter()
                        .map(|n| (SpatialSource::Projectors, Some(n.clone()))),
                )
                .chain((projectors.len() > 1).then_some((SpatialSource::Projectors, None)));
                for choice in choices {
                    let text = name(&choice);
                    if ui.selectable_label(current == choice, text).clicked() {
                        (config.source, config.projector) = choice;
                        dirty = true;
                    }
                }
            })
            .response
            .labelled_by(label.id);
        if state.spatial.is_loaded() && !state.spatial.source_live {
            ui.label(
                egui::RichText::new("no picture from it yet")
                    .size(11.0)
                    .weak(),
            );
        }
    });
    dirty |= ui
        .checkbox(&mut config.probe_preview, "Show pixel colours")
        .changed();
    dirty |= ui
        .checkbox(&mut config.bypass, "Bypass")
        .on_hover_text(
            "Hold the rig still: no render or projector capture, and its DMX \
             holds the last look. Off, it still rests while its view is hidden \
             and no device sends it.",
        )
        .changed();
    ui.label(
        egui::RichText::new(
            "The source is projected through the rig: each pixel takes the colour \
             of the picture where it sits. Its DMX goes out with the OUTPUT \
             lighting device that carries it, patched there.",
        )
        .size(11.0)
        .weak(),
    );
    // The trims are part of the patch, on the output that sends the rig.
    if let Some(output) = state
        .stage
        .lighting_outputs
        .iter_mut()
        .find(|o| o.spatial.is_some())
        && let Some(patch) = output.spatial.as_mut()
    {
        ui.separator();
        ui.label(egui::RichText::new(format!("Colour · sent by {}", output.name)).strong());
        dirty |= color_editor(ui, &mut patch.color, egui::IdSalt::new("rig_color"));
    }
    // Each virtual projector's nudge from where it starts.
    for name in &state.spatial.projectors {
        ui.separator();
        let nudge = state
            .stage
            .spatial
            .projectors
            .entry(name.clone())
            .or_default();
        egui::CollapsingHeader::new(format!("Projector {name}"))
            .id_salt(("projector_nudge", name))
            .show(ui, |ui| {
                egui::Grid::new(("nudge", name))
                    .num_columns(2)
                    .show(ui, |ui| {
                        let [x, y, z] = &mut nudge.offset;
                        // Bounded, so a typed `inf` or `nan` can't reach the
                        // rig or the saved set (#35); wide, so no set saved
                        // before the bound moves when it's opened.
                        for (label, value, speed, suffix) in [
                            ("move x", x, 0.01, " m"),
                            ("move y", y, 0.01, " m"),
                            ("move z", z, 0.01, " m"),
                            ("yaw", &mut nudge.yaw, 0.1, "°"),
                            ("pitch", &mut nudge.pitch, 0.1, "°"),
                            ("lens", &mut nudge.fov, 0.1, "°"),
                        ] {
                            let label = ui.label(label);
                            let value = egui::DragValue::new(value).range(-1e5..=1e5);
                            dirty |= ui
                                .add(value.speed(speed).suffix(suffix))
                                .labelled_by(label.id)
                                .changed();
                            ui.end_row();
                        }
                    });
                if ui.button("Reset to the model").clicked() {
                    *nudge = Default::default();
                    dirty = true;
                }
            });
    }
    if dirty {
        state.save_workspace();
    }
}
