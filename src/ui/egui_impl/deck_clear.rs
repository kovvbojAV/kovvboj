//! The confirm dialog behind a deck's Clear button.

/// While `open` is `Some` (its value is the "also clear the deck FX" tick),
/// ask whether to clear `deck`. Returns that tick once Clear is pressed;
/// Cancel, Escape or a click outside closes it with nothing done.
pub(super) fn confirm(
    ctx: &egui::Context,
    mixer: &rustjay_mixer::Mixer,
    deck: usize,
    open: &mut Option<bool>,
) -> Option<bool> {
    let with_fx = open.as_mut()?;
    let layers = (0..mixer.channels.len())
        .filter(|&i| mixer.deck_of_channel(i) == Some(deck))
        .count();
    let fx = mixer
        .groups
        .iter()
        .find(|g| g.uuid == [crate::DECK_A, crate::DECK_B][deck])
        .map_or(0, |g| g.chain.len());
    let undo = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Z);
    let modal = egui::Modal::new(egui::Id::unique(("clear_deck", deck))).show(ctx, |ui| {
        ui.heading(format!("Clear deck {}?", ["A", "B"][deck]));
        ui.label(format!(
            "Removes its {layers} layer{}. {} brings them back, but not their modulation.",
            if layers == 1 { "" } else { "s" },
            ctx.format_shortcut(&undo)
        ));
        ui.checkbox(with_fx, format!("Also clear the deck FX ({fx})"));
        ui.horizontal(|ui| {
            let cancel = ui.button("Cancel").clicked();
            (ui.button("Clear").clicked(), cancel)
        })
        .inner
    });
    let (clear, cancel) = modal.inner;
    let tick = *with_fx;
    if clear || cancel || modal.should_close() {
        *open = None;
    }
    clear.then_some(tick)
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use egui_kittest::kittest::Queryable;

    #[test]
    fn clear_asks_first_and_carries_the_fx_tick() {
        let app = KovvbojAppState::default();
        crate::ensure_decks(&mut app.mixer.lock().unwrap());
        let mut harness = egui_kittest::Harness::builder().build_ui_state(
            |ui, (tab, app, engine): &mut (DeckTab, KovvbojAppState, EngineState)| {
                tab.draw(ui, app, engine)
            },
            (DeckTab::for_deck(1), app, EngineState::new()),
        );
        harness.get_by_label("Clear the deck…").click();
        harness.run();
        assert_eq!(
            harness.state().1.pending_deck_clear,
            None,
            "cleared unasked"
        );
        harness.get_by_label("Also clear the deck FX (0)").click();
        harness.run();
        harness.get_by_label("Clear").click();
        harness.run();
        assert_eq!(harness.state().1.pending_deck_clear, Some((1, true)));
        assert!(
            harness.query_by_label("Clear").is_none(),
            "the dialog stays open"
        );
    }
}
