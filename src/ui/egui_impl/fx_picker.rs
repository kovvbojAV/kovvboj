//! The native shader picker behind every chain strip's "Add FX…".

/// Ask for an ISF shader on a background thread. The pick lands in `pending`,
/// which the tab that drew the button drains next frame, so `pending` has to
/// be that tab's own slot: one nothing drains drops the pick on the floor.
pub(super) fn spawn_effect_picker(
    pending: &std::sync::Arc<std::sync::Mutex<Option<crate::PendingEffect>>>,
    ctx: &egui::Context,
    target: crate::EffectTarget,
) {
    let pending = pending.clone();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        if let Some(path) = pick_shader() {
            if let Ok(mut guard) = pending.lock() {
                *guard = Some(crate::PendingEffect {
                    path,
                    target,
                    index: None,
                });
            }
            ctx.request_repaint();
        }
    });
}

#[cfg(not(test))]
fn pick_shader() -> Option<std::path::PathBuf> {
    rfd::FileDialog::new()
        .add_filter("ISF Shader", &["fs"])
        .set_title("Pick an ISF shader (.fs)")
        .pick_file()
}

/// A test can't drive a native dialog, so this one picks at once.
#[cfg(test)]
fn pick_shader() -> Option<std::path::PathBuf> {
    Some("picked.fs".into())
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use egui_kittest::kittest::Queryable;

    /// A deck's ➕ handed the picker a slot nothing read, so the shader you
    /// picked was dropped and the deck's chain never changed.
    #[test]
    fn plus_on_a_deck_chain_adds_to_that_deck() {
        let app = KovvbojAppState::default();
        crate::ensure_decks(&mut app.mixer.lock().unwrap());
        let mut harness = egui_kittest::Harness::builder().build_ui_state(
            |ui, (tab, app, engine): &mut (DeckTab, KovvbojAppState, EngineState)| {
                tab.draw(ui, app, engine)
            },
            (DeckTab::for_deck(1), app, EngineState::new()),
        );
        harness.get_by_label("Add FX…").click();
        // The pick arrives from a thread; the tab collects it on a later frame.
        for _ in 0..200 {
            harness.run();
            if !harness.state().1.pending_effects.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let queued: Vec<_> = harness.state().1.pending_effects.iter().collect();
        assert!(
            matches!(
                queued.as_slice(),
                [crate::PendingEffect { target: crate::EffectTarget::Group { group_uuid }, .. }]
                    if group_uuid == crate::DECK_B
            ),
            "the pick should go to deck B's chain, got {queued:?}"
        );
    }
}
