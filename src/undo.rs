//! ⌘Z and ⇧⌘Z: structural edits replay a whole graph, discrete UI edits
//! put back one param.

use crate::KovvbojAppState;
use rustjay_mixer::Mixer;

/// One step of ⌘Z.
#[derive(Clone)]
pub enum UndoEntry {
    /// A structural edit: the whole graph before it, replayed (which
    /// rebuilds every source).
    Topology(crate::scene::Topology),
    /// A deliberate discrete edit in the UI: just this value goes back.
    Param {
        key: String,
        before: f32,
        after: f32,
    },
}

/// The edits ⌘Z steps back through, and those it undid that ⇧⌘Z can redo.
/// One field, so the UI can record into it while it holds the mixer.
#[derive(Default)]
pub struct UndoHistory {
    pub undo: Vec<UndoEntry>,
    pub redo: Vec<UndoEntry>,
}

impl UndoHistory {
    /// Record a fresh edit: capped at [`KovvbojAppState::UNDO_DEPTH`], and
    /// anything undone can no longer be redone.
    pub fn push(&mut self, entry: UndoEntry) {
        self.undo.push(entry);
        if self.undo.len() > KovvbojAppState::UNDO_DEPTH {
            self.undo.remove(0);
        }
        self.redo.clear();
    }
}

impl KovvbojAppState {
    /// How many edits you can step back through.
    ///
    /// Deep enough to cover a run of mistakes, shallow enough that the stack is
    /// never worth thinking about — each entry is a whole graph description.
    pub const UNDO_DEPTH: usize = 32;

    /// Record the current graph so the next structural edit can be undone.
    ///
    /// Call this *before* mutating, with the mixer already locked. Continuous
    /// param edits deliberately do not push: sliders, MIDI, LFOs and OSC would
    /// make the stack noise rather than history. Discrete ones clicked in the
    /// UI push an [`UndoEntry::Param`] instead.
    pub fn push_undo_from(&mut self, mixer: &Mixer) {
        let topology = crate::scene::Topology::from_mixer(mixer, &self.layer_sources);
        self.history.push(UndoEntry::Topology(topology));
    }

    /// [`push_undo_from`](Self::push_undo_from) for callers that do not already
    /// hold the mixer lock.
    pub fn push_undo(&mut self) {
        let snapshot = {
            let Ok(mixer) = self.mixer.lock() else {
                return;
            };
            crate::scene::Topology::from_mixer(&mixer, &self.layer_sources)
        };
        self.history.push(UndoEntry::Topology(snapshot));
    }

    /// Step back one edit. Takes effect on the next `prepare()`.
    ///
    /// ponytail: replaying a whole topology rebuilds every source, so an undo
    /// costs a hitch and restarts video playback. Acceptable for structural
    /// edits; the upgrade path is a diff-based apply that only touches the nodes
    /// that actually changed.
    pub fn undo(&mut self) -> bool {
        let Some(entry) = self.history.undo.pop() else {
            return false;
        };
        let back = self.step(entry, false);
        self.history.redo.push(back);
        true
    }

    /// Step forward again after an undo.
    pub fn redo(&mut self) -> bool {
        let Some(entry) = self.history.redo.pop() else {
            return false;
        };
        let back = self.step(entry, true);
        self.history.undo.push(back);
        true
    }

    /// Land an undo (`forward` false) or redo entry, and return the entry
    /// that steps back over it: the graph as it is now, or the same param.
    fn step(&mut self, entry: UndoEntry, forward: bool) -> UndoEntry {
        match entry {
            UndoEntry::Topology(topology) => {
                let now = self
                    .mixer
                    .lock()
                    .map(|m| crate::scene::Topology::from_mixer(&m, &self.layer_sources))
                    .unwrap_or_else(|_| topology.clone());
                self.pending_topology = Some(topology);
                UndoEntry::Topology(now)
            }
            UndoEntry::Param { key, before, after } => {
                let value = if forward { after } else { before };
                self.restore_params.push((key.clone(), value));
                UndoEntry::Param { key, before, after }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A blend-mode change goes back and forth as just its value: no graph
    /// replay, which would restart every clip.
    #[test]
    fn a_discrete_edit_undoes_and_redoes_only_its_value() {
        let mut state = KovvbojAppState::default();
        state.history.push(UndoEntry::Param {
            key: "ch_a_blend".into(),
            before: 0.0,
            after: 3.0,
        });

        assert!(state.undo());
        assert_eq!(state.restore_params, [("ch_a_blend".to_string(), 0.0)]);
        assert!(state.pending_topology.is_none(), "no graph replay");

        state.restore_params.clear();
        assert!(state.redo());
        assert_eq!(state.restore_params, [("ch_a_blend".to_string(), 3.0)]);
        assert_eq!(state.history.undo.len(), 1, "redo makes it undoable again");
    }

    #[test]
    fn undo_stack_caps_depth_and_redo_clears_on_a_fresh_edit() {
        let mut state = KovvbojAppState::default();

        // More pushes than the cap: the oldest entries fall off the bottom.
        for _ in 0..(KovvbojAppState::UNDO_DEPTH + 5) {
            state.push_undo();
        }
        assert_eq!(
            state.history.undo.len(),
            KovvbojAppState::UNDO_DEPTH,
            "the stack must stay capped"
        );

        assert!(state.undo(), "an undo should be available");
        assert_eq!(state.history.redo.len(), 1, "undo feeds the redo stack");
        assert!(
            state.pending_topology.is_some(),
            "undo queues a topology for the next prepare()"
        );

        state.pending_topology = None;
        assert!(state.redo(), "a redo should be available");
        assert!(state.history.redo.is_empty());
        assert!(state.pending_topology.is_some());

        // Any fresh edit invalidates the redo history.
        state.undo();
        assert_eq!(state.history.redo.len(), 1);
        state.push_undo();
        assert!(
            state.history.redo.is_empty(),
            "a new edit must drop what was undone"
        );
    }

    #[test]
    fn undo_and_redo_report_false_when_there_is_nothing_to_do() {
        let mut state = KovvbojAppState::default();
        assert!(!state.undo());
        assert!(!state.redo());
        assert!(state.pending_topology.is_none());
    }
}
