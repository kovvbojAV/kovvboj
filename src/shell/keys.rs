//! The control window's own shortcuts, read in one place so each ⇧⌘ chord is
//! tried before its ⌘ twin: `consume_key` ignores an extra Shift, so ⌘Z read
//! first took ⇧⌘Z and redo never ran. The engine's window keys (⌘B tap tempo,
//! ⌘Q quit) leave every ⇧⌘ chord to us. ⌘ is Ctrl off macOS.

use super::Mode;
use egui::{Key, KeyboardShortcut, Modifiers};

const CMD: Modifiers = Modifiers::COMMAND;
const SHIFT_CMD: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);

// The shortcuts a menu or tooltip names. Label them with
// `Context::format_shortcut`: ⌘ on macOS, Ctrl elsewhere.
pub(super) const REDO: KeyboardShortcut = KeyboardShortcut::new(SHIFT_CMD, Key::Z);
pub(super) const UNDO: KeyboardShortcut = KeyboardShortcut::new(CMD, Key::Z);
pub(super) const TAKE: KeyboardShortcut = KeyboardShortcut::new(CMD, Key::T);
pub(super) const SAVE: KeyboardShortcut = KeyboardShortcut::new(CMD, Key::S);
pub(super) const OPEN: KeyboardShortcut = KeyboardShortcut::new(CMD, Key::O);

/// The TAKE button's tooltip, naming its shortcut.
pub(super) fn take_hint(ctx: &egui::Context) -> String {
    format!(
        "Crossfade to the other deck ({})",
        ctx.format_shortcut(&TAKE)
    )
}

/// What the shortcuts asked for this frame.
pub(super) struct Keys {
    pub redo: bool,
    /// ⇧⌘A / ⇧⌘B: deck A (0) or B (1).
    pub mute_deck: Option<usize>,
    pub undo: bool,
    pub take: bool,
    pub save: bool,
    pub open: bool,
    /// ⌘1 / ⌘2 / ⌘3: MIX, STAGE, OUTPUT.
    pub mode: Option<Mode>,
    /// ⌘. : the library and inspector hidden.
    pub focus: bool,
}

/// Consume this frame's shortcuts. Field order is evaluation order.
pub(super) fn read(i: &mut egui::InputState) -> Keys {
    Keys {
        redo: i.consume_shortcut(&REDO),
        mute_deck: [Key::A, Key::B]
            .into_iter()
            .position(|k| i.consume_key(SHIFT_CMD, k)),
        undo: i.consume_shortcut(&UNDO),
        take: i.consume_shortcut(&TAKE),
        save: i.consume_shortcut(&SAVE),
        open: i.consume_shortcut(&OPEN),
        mode: Mode::ALL
            .into_iter()
            .zip([Key::Num1, Key::Num2, Key::Num3])
            .find(|(_, k)| i.consume_key(CMD, *k))
            .map(|((mode, _), _)| mode),
        focus: i.consume_key(CMD, Key::Period),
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

    /// A label comes from its shortcut through `Context::format_shortcut`,
    /// so it can't drift from the key and reads Ctrl off macOS. A ⌘, ⇧ or
    /// "Ctrl+" typed outside this file is a label that does neither.
    #[test]
    fn shortcut_labels_are_formatted_not_typed() {
        let mut typed = Vec::new();
        let mut dirs = vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && !path.ends_with("shell/keys.rs")
                {
                    let src = std::fs::read_to_string(&path).unwrap();
                    for (n, line) in src.lines().enumerate() {
                        // ponytail: a `//` inside a string ends the code early,
                        // so a label after a URL would be missed, never invented.
                        let code = line.split("//").next().unwrap_or_default();
                        if code.contains(['⌘', '⇧']) || code.contains("Ctrl+") {
                            typed.push(format!("{}:{}: {}", path.display(), n + 1, line.trim()));
                        }
                    }
                }
            }
        }
        assert!(
            typed.is_empty(),
            "shortcut labels typed by hand:\n{}",
            typed.join("\n")
        );
    }
}
