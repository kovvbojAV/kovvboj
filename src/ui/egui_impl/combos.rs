//! The discrete pickers — blend, loop and trigger modes — and the one
//! write every deliberate discrete edit goes through, which ⌘Z can undo; and
//! a text field that applies its value only when you're done typing.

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
#[cfg(feature = "projection")]
/// A single-line text field that edits a draft and writes it to `value` only
/// on Enter or when it loses focus, and only text `accept`s; Escape drops the
/// draft. A value applied as it's typed acts on every keystroke: a lighting
/// output was rebuilt to each half-typed or emptied address, sending to the
/// whole subnet (#40). Returns the field's response and whether `value`
/// changed.
pub(super) fn commit_on_blur(
    ui: &mut egui::Ui,
    value: &mut String,
    width: f32,
    hint: &str,
    accept: impl Fn(&str) -> bool,
) -> (egui::Response, bool) {
    let key = ui.next_auto_id().with("draft");
    // The draft and the value it started from. A value changed meanwhile by
    // something else (a show opened, the API) wins over the draft, as egui's
    // DragValue lets it.
    let (mut draft, base) = ui
        .data(|d| d.get_temp::<(String, String)>(key))
        .filter(|(_, base)| base == value)
        .unwrap_or_else(|| (value.clone(), value.clone()));
    let edit = egui::TextEdit::singleline(&mut draft).desired_width(width);
    let response = ui.add(edit.hint_text(hint));
    // From the raw input: a shortcut drawn earlier may have consumed it.
    let escaped = ui.input(|i| {
        i.raw.events.iter().any(|e| {
            matches!(
                e,
                egui::Event::Key {
                    key: egui::Key::Escape,
                    pressed: true,
                    ..
                }
            )
        })
    });
    let changed = response.lost_focus() && !escaped && draft != base && accept(&draft);
    if changed {
        *value = draft.clone();
    }
    // egui's own focus, not the window's: switching to another app keeps it.
    if ui.memory(|m| m.has_focus(response.id)) {
        ui.data_mut(|d| d.insert_temp(key, (draft, base)));
    } else {
        ui.data_mut(|d| d.remove::<(String, String)>(key));
    }
    (response, changed)
}

#[cfg(feature = "projection")]
/// A lighting output's transport rows in its card's grid: dest IP, priority,
/// fps. Each applies when you're done with it (Enter, or leaving the field),
/// not per keystroke: a running sender follows them (#40). Returns whether
/// any changed.
pub(super) fn transport_rows(
    ui: &mut egui::Ui,
    transport: &mut crate::stage::LightingTransport,
    kind: &crate::stage::OutputType,
) -> bool {
    let mut dirty = false;
    // Blank sends to the protocol's default, and so does anything that is not
    // an address — say which, rather than let a typo quietly broadcast.
    let fallback = match kind {
        crate::stage::OutputType::ArtNet => "broadcast",
        _ => "multicast",
    };
    let label = ui.label("dest IP");
    ui.vertical(|ui| {
        // Empty (the default) or an address: anything else isn't taken.
        let address =
            |t: &str| t.trim().is_empty() || t.trim().parse::<std::net::Ipv4Addr>().is_ok();
        let (field, changed) = commit_on_blur(ui, &mut transport.dest_ip, 150.0, fallback, address);
        field.labelled_by(label.id);
        dirty |= changed;
        let ip = transport.dest_ip.trim();
        if !ip.is_empty() && ip.parse::<std::net::Ipv4Addr>().is_err() {
            let warn = ui.visuals().warn_fg_color;
            ui.colored_label(warn, format!("Not an IPv4 address — sending {fallback}"));
        }
    });
    ui.end_row();
    let label = ui.label("priority");
    let priority = egui::DragValue::new(&mut transport.priority)
        .speed(1)
        .range(0..=200);
    let priority = ui.add(priority.update_while_editing(false));
    dirty |= priority.labelled_by(label.id).changed();
    ui.end_row();
    let label = ui.label("fps");
    let fps = egui::DragValue::new(&mut transport.fps)
        .speed(1)
        .range(1.0..=100.0);
    let fps = ui.add(fps.update_while_editing(false));
    dirty |= fps.labelled_by(label.id).changed();
    ui.end_row();
    dirty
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

    /// A typed address reaches the value only on Enter, never keystroke by
    /// keystroke (#40).
    #[cfg(feature = "projection")]
    #[test]
    fn a_typed_value_applies_on_enter_only() {
        let mut harness = egui_kittest::Harness::builder().build_ui_state(
            |ui, value: &mut String| {
                commit_on_blur(ui, value, 150.0, "broadcast", |_| true);
            },
            "10.0.0.21".to_string(),
        );
        let field = harness.get_by_role(egui::accesskit::Role::TextInput);
        field.focus();
        field.type_text("5");
        harness.run();
        assert_eq!(harness.state(), "10.0.0.21", "applied while typing");
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert_eq!(harness.state(), "10.0.0.215");
    }

    /// A field with `accept` and a shortcut drawn before it that consumes
    /// Escape, as focus mode's does, with "10.0.0.21" in it, focused and
    /// typed into.
    #[cfg(feature = "projection")]
    fn typed_into(accept: fn(&str) -> bool, text: &str) -> egui_kittest::Harness<'static, String> {
        let mut harness = egui_kittest::Harness::builder().build_ui_state(
            move |ui, value: &mut String| {
                ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
                commit_on_blur(ui, value, 150.0, "broadcast", accept);
            },
            "10.0.0.21".to_string(),
        );
        let field = harness.get_by_role(egui::accesskit::Role::TextInput);
        field.focus();
        field.type_text(text);
        harness.run();
        harness
    }

    /// A value changed by something else while the field is focused (a show
    /// opened, the API) wins over the draft (#90's review).
    #[cfg(feature = "projection")]
    #[test]
    fn an_outside_change_wins_over_a_draft() {
        let mut harness = typed_into(|_| true, "5");
        *harness.state_mut() = "2.0.0.50".to_string();
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert_eq!(harness.state(), "2.0.0.50", "the draft wrote over it");
    }

    /// Escape drops the draft even after a shortcut drawn earlier consumed it.
    #[cfg(feature = "projection")]
    #[test]
    fn escape_drops_the_draft_even_once_consumed() {
        let mut harness = typed_into(|_| true, "5");
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert_eq!(harness.state(), "10.0.0.21", "Escape committed the draft");
    }

    /// The card's dest IP takes an address or nothing, never other text.
    #[cfg(feature = "projection")]
    #[test]
    fn the_dest_ip_takes_only_an_address() {
        let transport = crate::stage::LightingTransport {
            dest_ip: "10.0.0.21".into(),
            ..Default::default()
        };
        let mut harness = egui_kittest::Harness::builder().build_ui_state(
            |ui, transport: &mut crate::stage::LightingTransport| {
                egui::Grid::new("t").show(ui, |ui| {
                    let kind = crate::stage::OutputType::ArtNet;
                    transport_rows(ui, transport, &kind);
                });
            },
            transport,
        );
        let field = harness.get_by_role(egui::accesskit::Role::TextInput);
        field.focus();
        field.type_text(".local");
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert_eq!(
            harness.state().dest_ip,
            "10.0.0.21",
            "a non-address was taken"
        );
    }

    /// Text the field doesn't accept isn't committed.
    #[cfg(feature = "projection")]
    #[test]
    fn rejected_text_is_not_committed() {
        let mut harness = typed_into(|t| t.parse::<std::net::Ipv4Addr>().is_ok(), "x");
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert_eq!(harness.state(), "10.0.0.21", "a non-address was committed");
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
