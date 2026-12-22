//! The Calibrate window, driven through the real shell for a frame at a time.

use super::{EguiControlGui, EngineState, KovvbojShell};
use rustjay_engine::prelude::AnyEguiShell;

/// The bug (#37): unticking View → Calibrate hid the window mid-run, but
/// only its close button stopped the run, so one LED stayed lit and every
/// lighting output kept leaving the run's universes dark.
#[test]
fn hiding_calibrate_from_the_view_menu_stops_the_run() {
    let mut shell = KovvbojShell::new();
    let mut app = crate::KovvbojAppState::default();
    let mut engine = EngineState::default();
    engine.audio.enabled = false;
    let mut host = EguiControlGui::new(std::sync::Arc::new(engine.into())).unwrap();
    let ctx = egui::Context::default();
    let mut frame = |shell: &mut KovvbojShell| {
        let mut out = ctx.run_ui(Default::default(), |ui| shell.draw(ui, &mut app, &mut host));
        out.textures_delta.clear(); // no renderer here, as egui asks
        app.calibrating_universes
            .as_ref()
            .map(|u| u.lock().unwrap().clone())
            .unwrap_or_default()
    };
    shell.show_calibrate = true;
    frame(&mut shell); // the first frame's set-up, before the run starts its clock
    shell.ledmap.start_offline();
    assert!(!frame(&mut shell).is_empty(), "a run holds its universes");
    shell.show_calibrate = false; // what unticking the menu item does
    assert!(
        frame(&mut shell).is_empty(),
        "hiding the window stops the run"
    );
}
