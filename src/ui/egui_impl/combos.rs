//! The discrete pickers — blend, loop and trigger modes — and the one
//! write every deliberate discrete edit goes through, which ⌘Z can undo.

use super::*;

/// Helper: draw a blend-mode combo bound to a canonical engine param key.
/// Blend picker sized for the deck row.
///
/// [`blend_combo`] sizes itself to `available_width`, which is right in the
/// inspector's vertical stack but ruinous in a right-aligned row — it takes
/// the whole line and overlaps the deck name.
pub(super) fn blend_combo_compact(
    ui: &mut egui::Ui,
    history: &mut crate::UndoHistory,
    engine: &mut EngineState,
    key: &str,
) {
    let mut idx = engine.get_param_base(key).unwrap_or(0.0).round() as usize;
    let prev = idx;
    let names: Vec<&str> = BlendMode::all().iter().map(|m| m.short_name()).collect();
    // Four monospace characters and the arrow; 74 left a gap the layer
    // row could not afford.
    egui::ComboBox::from_id_salt(key)
        .width(62.0)
        .selected_text(*names.get(idx).unwrap_or(&"???"))
        .show_ui(ui, |ui| {
            for (i, name) in names.iter().enumerate() {
                if ui.selectable_label(idx == i, *name).clicked() {
                    idx = i;
                }
            }
        })
        .response
        .on_hover_text("Blend mode");
    if idx != prev {
        set_discrete(history, engine, key, idx as f32);
    }
}

pub(super) fn blend_combo(
    ui: &mut egui::Ui,
    history: &mut crate::UndoHistory,
    engine: &mut EngineState,
    key: &str,
    label: &str,
) {
    let mut idx = engine.get_param_base(key).unwrap_or(0.0).round() as usize;
    let prev = idx;
    let names: Vec<&str> = BlendMode::all().iter().map(|m| m.short_name()).collect();
    ui.horizontal(|ui| {
        let label = ui.label(label);
        egui::ComboBox::from_id_salt(key)
            .width(ui.available_width())
            .selected_text(*names.get(idx).unwrap_or(&"???"))
            .show_ui(ui, |ui| {
                for (i, name) in names.iter().enumerate() {
                    if ui.selectable_label(idx == i, *name).clicked() {
                        idx = i;
                    }
                }
            })
            .response
            .labelled_by(label.id);
    });
    if idx != prev {
        set_discrete(history, engine, key, idx as f32);
    }
}

/// Helper: draw a loop-mode combo bound to a canonical engine param key.
/// 0 = None, 1 = Loop, 2 = PingPong (matches FfmpegSource/HapSource).
pub(super) fn loop_combo(
    ui: &mut egui::Ui,
    history: &mut crate::UndoHistory,
    engine: &mut EngineState,
    key: &str,
    label: &str,
) {
    let mut idx = engine.get_param_base(key).unwrap_or(1.0).round() as usize;
    let prev = idx;
    let names = ["None", "Loop", "PingPong"];
    ui.horizontal(|ui| {
        let label = ui.label(label);
        egui::ComboBox::from_id_salt(key)
            .width(ui.available_width())
            .selected_text(*names.get(idx).unwrap_or(&"???"))
            .show_ui(ui, |ui| {
                for (i, name) in names.iter().enumerate() {
                    if ui.selectable_label(idx == i, *name).clicked() {
                        idx = i;
                    }
                }
            })
            .response
            .labelled_by(label.id);
    });
    if idx != prev {
        set_discrete(history, engine, key, idx as f32);
    }
}

/// How the `playing` parameter is read: latch, gate or one-shot.
pub(super) fn trigger_combo(
    ui: &mut egui::Ui,
    history: &mut crate::UndoHistory,
    engine: &mut EngineState,
    key: &str,
) {
    let names = ["Latch", "Gate", "One-shot"];
    let mut idx = engine.get_param_base(key).unwrap_or(0.0).round() as usize;
    let prev = idx;
    ui.horizontal(|ui| {
        ui.label("Trigger");
        egui::ComboBox::from_id_salt(key)
            .width(ui.available_width())
            .selected_text(*names.get(idx).unwrap_or(&"???"))
            .show_ui(ui, |ui| {
                for (i, name) in names.iter().enumerate() {
                    if ui.selectable_label(idx == i, *name).clicked() {
                        idx = i;
                    }
                }
            })
            .response
            .on_hover_text(
                "Latch: play/pause as told. Gate: plays while held. \
                 One-shot: one press plays it through once.",
            );
    });
    if idx != prev {
        set_discrete(history, engine, key, idx as f32);
    }
}

/// A deliberate discrete edit in the UI (a blend, loop or trigger mode, a
/// switch): set the base and record it for ⌘Z, where just this value goes
/// back. Sliders, MIDI, LFOs and OSC don't record: they're continuous.
pub(super) fn set_discrete(
    history: &mut crate::UndoHistory,
    engine: &mut EngineState,
    key: &str,
    value: f32,
) {
    let before = engine.get_param_base(key).unwrap_or(value);
    if before != value {
        engine.set_param_base(key, value);
        history.push(crate::UndoEntry::Param {
            key: key.to_string(),
            before,
            after: value,
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable as _;

    fn engine_with(key: &str, base: f32) -> EngineState {
        let mut engine = EngineState::new();
        engine.param_descriptors = std::sync::Arc::new(vec![ParameterDescriptor {
            id: key.to_string(),
            name: key.to_string(),
            param_type: rustjay_core::ParamType::Float,
            min: 0.0,
            max: 20.0,
            default: base,
            step: 1.0,
            category: rustjay_core::ParamCategory::Color,
        }]);
        engine.custom_param_bases = vec![base];
        engine.custom_params = vec![base];
        engine
    }

    /// Picking a blend mode lands on ⌘Z's history as just that value.
    #[test]
    fn picking_a_blend_mode_can_be_undone() {
        let mut harness = egui_kittest::Harness::builder().build_ui_state(
            |ui, (history, engine): &mut (crate::UndoHistory, EngineState)| {
                blend_combo(ui, history, engine, "ch_a_blend", "Blend");
            },
            (
                crate::UndoHistory::default(),
                engine_with("ch_a_blend", 0.0),
            ),
        );
        harness
            .get_by_role_and_label(egui::accesskit::Role::ComboBox, "Blend")
            .click();
        harness.run();
        harness.get_by_label("Add").click();
        harness.run();

        let (history, engine) = harness.state();
        assert_eq!(engine.get_param_base("ch_a_blend"), Some(1.0));
        assert!(
            matches!(
                history.undo.as_slice(),
                [crate::UndoEntry::Param { key, before, after }]
                    if key == "ch_a_blend" && *before == 0.0 && *after == 1.0
            ),
            "the pick is one undoable entry"
        );
    }

    /// Re-picking the current value is not an edit.
    #[test]
    fn setting_the_same_value_records_nothing() {
        let mut history = crate::UndoHistory::default();
        let mut engine = engine_with("ch_a_loop", 1.0);
        set_discrete(&mut history, &mut engine, "ch_a_loop", 1.0);
        assert!(history.undo.is_empty());
    }
}
