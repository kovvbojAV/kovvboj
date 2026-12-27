//! MIX / STAGE / OUTPUT, MIX's focus toggle, and Escape out of focus.

use super::*;

impl KovvbojShell {
    /// MIX / STAGE / OUTPUT, and MIX's focus toggle.
    ///
    /// The switcher always stays visible: it costs one row, and hiding it would
    /// mean leaving focus just to change mode.
    pub(super) fn mode_switcher(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (mode, label) in Mode::ALL {
                let text = egui::RichText::new(label)
                    .size(14.0)
                    .family(display_family(ui.ctx()));
                if ui.selectable_label(self.mode == mode, text).clicked() {
                    self.mode = mode;
                }
            }
            // Only MIX has anything to hide — the other modes drop the library
            // and inspector on their own, so the button would be inert there.
            if self.mode == Mode::Mix {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let hint = if self.focus {
                        "Show the library and inspector (Esc)"
                    } else {
                        "Hide the library and inspector"
                    };
                    if crate::ui::icons::icon_toggle(
                        ui,
                        crate::ui::icons::Icon::Maximize,
                        hint,
                        self.focus,
                    )
                    .clicked()
                    {
                        self.focus = !self.focus;
                    }
                });
            }
        });

        // Escape leaves focus, but not while the About box (drawn after this)
        // is up, nor while a field was being edited: there it drops the edit.
        let was_editing = editing_last_frame(ui.ctx());
        if self.focus && self.about_opened_at.is_none() && !was_editing && escape(ui.ctx()) {
            self.focus = false;
        }
    }
}

/// Whether a field had the keyboard last frame. Asked on the frame Escape is
/// pressed, "now" can't say: egui drops keyboard focus at the start of any
/// frame with an Escape in it, before anything reads it. Records this frame
/// for the next, so call it once a frame.
pub(super) fn editing_last_frame(ctx: &egui::Context) -> bool {
    let id = egui::Id::unique("kovvboj_shell_editing");
    let was = ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    let now = ctx.egui_wants_keyboard_input();
    ctx.data_mut(|d| d.insert_temp(id, now));
    was
}

/// Take a plain Escape, if one was pressed this frame.
fn escape(ctx: &egui::Context) -> bool {
    ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;

    /// Escape on a value being typed into, in focus mode, cancels the edit
    /// and keeps focus mode: the shell used to take it first, and the field
    /// committed the cancelled value (#90's review).
    #[test]
    fn escape_cancels_an_edit_before_it_leaves_focus() {
        let mut harness = egui_kittest::Harness::builder().build_ui_state(
            |ui, (focus, fps): &mut (bool, f32)| {
                let was_editing = editing_last_frame(ui.ctx());
                if *focus && !was_editing && escape(ui.ctx()) {
                    *focus = false;
                }
                let label = ui.label("fps");
                let value = egui::DragValue::new(fps).range(1.0..=100.0);
                ui.add(value.update_while_editing(false))
                    .labelled_by(label.id);
            },
            (true, 44.0),
        );
        let field = harness.get_by_role(egui::accesskit::Role::SpinButton);
        field.focus();
        harness.run();
        field_type(&mut harness, "5");
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert_eq!(harness.state().1, 44.0, "Escape committed the edit");
        assert!(harness.state().0, "the edit's Escape also left focus mode");
    }

    fn field_type(harness: &mut egui_kittest::Harness<'_, (bool, f32)>, text: &str) {
        harness
            .get_by_role(egui::accesskit::Role::SpinButton)
            .type_text(text);
        harness.run();
    }
}
