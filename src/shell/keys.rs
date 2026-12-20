//! The control window's own shortcuts, read in one place so each ⇧⌘ chord is
//! tried before its ⌘ twin: `consume_key` ignores an extra Shift, so ⌘Z read
//! first took ⇧⌘Z and redo never ran. The engine's window keys (⌘B tap tempo,
//! ⌘Q quit) leave every ⇧⌘ chord to us. ⌘ is Ctrl off macOS.

use super::Mode;

/// What the shortcuts asked for this frame.
pub(super) struct Keys {
    pub redo: bool,
    /// ⇧⌘A / ⇧⌘B: deck A (0) or B (1).
    pub mute_deck: Option<usize>,
    pub undo: bool,
    pub take: bool,
    pub save: bool,
    /// ⌘1 / ⌘2 / ⌘3: MIX, STAGE, OUTPUT.
    pub mode: Option<Mode>,
    /// ⌘. : the library and inspector hidden.
    pub focus: bool,
}

/// Consume this frame's shortcuts. Field order is evaluation order.
pub(super) fn read(i: &mut egui::InputState) -> Keys {
    use egui::{Key, Modifiers};
    let cmd = Modifiers::COMMAND;
    let shift_cmd = cmd | Modifiers::SHIFT;
    Keys {
        redo: i.consume_key(shift_cmd, Key::Z),
        mute_deck: [Key::A, Key::B]
            .into_iter()
            .position(|k| i.consume_key(shift_cmd, k)),
        undo: i.consume_key(cmd, Key::Z),
        take: i.consume_key(cmd, Key::T),
        save: i.consume_key(cmd, Key::S),
        mode: Mode::ALL
            .into_iter()
            .zip([Key::Num1, Key::Num2, Key::Num3])
            .find(|(_, k)| i.consume_key(cmd, *k))
            .map(|((mode, _), _)| mode),
        focus: i.consume_key(cmd, Key::Period),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Key, Modifiers};

    fn press(modifiers: Modifiers, key: Key) -> Keys {
        let event = egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let input = egui::RawInput {
            events: vec![event],
            ..Default::default()
        };
        let mut keys = None;
        let ctx = egui::Context::default();
        // No renderer here: drop the font atlas the pass made, as egui asks.
        let mut output = ctx.run_ui(input, |ui| keys = Some(ui.input_mut(read)));
        output.textures_delta.clear();
        keys.unwrap()
    }

    /// ⇧⌘Z redoes rather than undoing, ⇧⌘B mutes deck B rather than reading
    /// as ⌘B, and a bare key is typing.
    #[test]
    fn shift_command_chords_beat_their_command_twins() {
        let cmd = Modifiers::COMMAND;
        let shift_cmd = cmd | Modifiers::SHIFT;
        let k = press(shift_cmd, Key::Z);
        assert!(k.redo && !k.undo, "⇧⌘Z redoes");
        let k = press(cmd, Key::Z);
        assert!(k.undo && !k.redo, "⌘Z undoes");
        assert_eq!(press(shift_cmd, Key::B).mute_deck, Some(1));
        assert!(press(cmd, Key::Num2).mode == Some(Mode::Stage));
        assert!(press(cmd, Key::Period).focus);
        let k = press(Modifiers::NONE, Key::Period);
        assert!(!k.focus && k.mode.is_none(), "a bare key is typing");
    }
}
