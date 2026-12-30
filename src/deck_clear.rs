//! Emptying a deck: what a deck's Clear button does, and what loading a saved
//! deck over one does first.

use crate::KovvbojAppState;
use rustjay_core::EngineState;

/// Remove every layer on the deck `deck` (its uuid), however deeply nested,
/// and the groups nested in it; with `fx`, its own chain as well. Their
/// modulation goes with them, as a layer removal's does. The deck itself
/// stays: it is furniture.
///
/// ponytail: the mixer keeps at least one channel (`remove_channel` refuses
/// the last), so a deck holding every layer in the set keeps one. It moves
/// up to the deck itself rather than pointing at a group that is gone.
pub(crate) fn clear_deck(state: &mut KovvbojAppState, engine: &EngineState, deck: &str, fx: bool) {
    let mut mixer = state.mixer.lock().unwrap_or_else(|e| e.into_inner());
    let on_deck = |m: &rustjay_mixer::Mixer, group: &str| m.top_level_ancestor(group) == deck;
    let doomed: Vec<String> = mixer
        .channels
        .iter()
        .filter(|c| c.group.as_deref().is_some_and(|g| on_deck(&mixer, g)))
        .map(|c| c.uuid.clone())
        .collect();
    let mut purged: Vec<String> = Vec::new();
    for layer in doomed {
        if let Some(i) = mixer.channels.iter().position(|c| c.uuid == layer)
            && mixer.remove_channel(i).is_ok()
        {
            state.layer_sources.remove(&layer);
            purged.push(format!("ch_{layer}_"));
        }
    }
    let nested: Vec<String> = mixer
        .groups
        .iter()
        .filter(|g| g.uuid != deck && on_deck(&mixer, &g.uuid))
        .map(|g| g.uuid.clone())
        .collect();
    mixer.groups.retain(|g| !nested.contains(&g.uuid));
    purged.extend(nested.iter().map(|g| format!("grp_{g}_")));
    for c in mixer.channels.iter_mut() {
        if c.group.as_ref().is_some_and(|g| nested.contains(g)) {
            c.group = Some(deck.to_string());
        }
    }
    if fx && let Some(g) = mixer.groups.iter_mut().find(|g| g.uuid == deck) {
        purged.extend(
            g.chain
                .drain(..)
                .map(|s| format!("grp_{deck}_fx{}_", s.uuid)),
        );
    }
    mixer.invalidate_composite_cache();
    if let Ok(mut m) = engine.modulation.lock() {
        for prefix in purged {
            m.remove_assignments_with_prefix(&prefix);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DECK_A, DECK_B};
    use rustjay_mixer::{Channel, EffectSlot};

    fn stub() -> Box<crate::sources::testing::StubSource> {
        Box::new(crate::sources::testing::StubSource)
    }

    /// Deck A holds `a`; deck B holds `b1` and, in a group, `b2` and `b3`, and
    /// carries one effect.
    fn set() -> KovvbojAppState {
        let app = KovvbojAppState::default();
        {
            let mut m = app.mixer.lock().unwrap();
            m.channels.clear();
            for (uuid, deck) in [
                ("a", DECK_A),
                ("b1", DECK_B),
                ("b2", DECK_B),
                ("b3", DECK_B),
            ] {
                let mut ch = Channel::new(uuid, uuid, stub());
                ch.group = Some(deck.to_string());
                m.add_channel(ch).unwrap();
            }
            crate::ensure_decks(&mut m);
            m.group_channels("g", "g", &["b2".into(), "b3".into()])
                .expect("two layers make a group");
            let b = m.groups.iter_mut().find(|g| g.uuid == DECK_B).unwrap();
            b.chain.push(EffectSlot::new(stub()));
        }
        app
    }

    fn layers(app: &KovvbojAppState) -> Vec<String> {
        let m = app.mixer.lock().unwrap();
        m.channels.iter().map(|c| c.uuid.clone()).collect()
    }

    fn deck_fx(app: &KovvbojAppState) -> usize {
        let m = app.mixer.lock().unwrap();
        m.groups
            .iter()
            .find(|g| g.uuid == DECK_B)
            .unwrap()
            .chain
            .len()
    }

    #[test]
    fn clearing_a_deck_takes_its_layers_and_groups_and_leaves_the_other_deck() {
        let mut app = set();
        clear_deck(&mut app, &EngineState::new(), DECK_B, false);
        assert_eq!(layers(&app), ["a"]);
        let m = app.mixer.lock().unwrap();
        assert!(
            m.groups.iter().all(|g| g.uuid != "g"),
            "the nested group stays"
        );
        assert!(
            m.groups.iter().any(|g| g.uuid == DECK_B),
            "the deck itself goes"
        );
        drop(m);
        assert_eq!(deck_fx(&app), 1, "the deck FX go without being asked to");
    }

    /// What modulated a cleared layer or a group nested in the deck goes;
    /// what modulated the other deck stays.
    #[test]
    fn clearing_a_deck_takes_its_modulation_and_no_one_elses() {
        let mut app = set();
        let engine = EngineState::new();
        {
            let mut m = engine.modulation.lock().unwrap();
            let lfo = m.add_source(rustjay_core::ModulationSource::sine_lfo(1.0));
            for param in ["ch_b2_opacity", "grp_g_opacity", "ch_a_opacity"] {
                m.assign(param, &lfo, 1.0, None);
            }
        }
        clear_deck(&mut app, &engine, DECK_B, false);
        let m = engine.modulation.lock().unwrap();
        let left: Vec<&String> = m
            .assignments_iter()
            .map(|(p, _)| p)
            .filter(|p| p.starts_with("ch_") || p.starts_with("grp_"))
            .collect();
        assert_eq!(left, ["ch_a_opacity"]);
    }

    #[test]
    fn the_deck_fx_go_only_when_asked() {
        let mut app = set();
        clear_deck(&mut app, &EngineState::new(), DECK_B, true);
        assert_eq!(deck_fx(&app), 0);
    }

    /// The mixer won't drop its last channel, so the survivor has to land
    /// somewhere that still exists.
    #[test]
    fn a_deck_holding_every_layer_keeps_one_on_the_deck() {
        let mut app = set();
        clear_deck(&mut app, &EngineState::new(), DECK_A, false);
        clear_deck(&mut app, &EngineState::new(), DECK_B, false);
        let m = app.mixer.lock().unwrap();
        assert_eq!(m.channels.len(), 1);
        assert_eq!(m.channels[0].group.as_deref(), Some(DECK_B));
    }
}
