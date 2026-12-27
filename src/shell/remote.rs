//! REC, view and screenshot requests: the REC button's logic, and what the
//! API asks the shell to do (`AppCommand::Record`, `ShowView`, `Screenshot`).

use super::KovvbojShell;
use rustjay_engine::prelude::EngineState;
use std::sync::{Arc, Mutex};

impl KovvbojShell {
    /// Does what the API asked for (`AppCommand::Record`, `ShowView`,
    /// `Screenshot`), as the REC button and the mode switcher would.
    #[cfg(feature = "api")]
    pub(super) fn remote_ui(
        &mut self,
        ctx: &egui::Context,
        app_state: &mut dyn std::any::Any,
        engine: &Arc<Mutex<EngineState>>,
    ) {
        use super::Mode;
        use crate::api_state::View;
        let Some(s) = app_state.downcast_mut::<crate::KovvbojAppState>() else {
            return;
        };
        let remote = std::mem::take(&mut s.remote);
        if let Some(view) = remote.view {
            self.mode = match view {
                View::Mix => Mode::Mix,
                View::Stage => Mode::Stage,
                View::Output => Mode::Output,
            };
        }
        if let Some(name) = remote.screenshot {
            let path = s
                .workspace
                .dir
                .join("screenshots")
                .join(format!("{name}.png"));
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                egui::ScreenshotCallback::new(move |image| {
                    std::thread::spawn(move || save_png(&path, &image));
                }),
            ));
        }
        if let Some(on) = remote.record {
            let master = engine.lock().map(|e| e.recording_active).unwrap_or(false);
            set_recording(on, master, app_state, engine);
        }
    }
}

/// The REC button: start the main-output recording, or stop everything it is
/// lit for (the main output, projectors and headless outputs).
pub(super) fn set_recording(
    on: bool,
    master_recording: bool,
    app_state: &mut dyn std::any::Any,
    engine: &Arc<Mutex<EngineState>>,
) {
    if !on {
        if master_recording && let Ok(mut e) = engine.lock() {
            e.output_command = rustjay_core::OutputCommand::StopRecording;
        }
        #[cfg(feature = "projection")]
        if let Some(s) = app_state.downcast_mut::<crate::KovvbojAppState>() {
            for p in &mut s.stage.projectors {
                p.recording.set(false);
            }
            for h in &mut s.stage.headless_outputs {
                h.recording.set(false);
            }
        }
    } else if !master_recording
        && let Some(s) = app_state.downcast_ref::<crate::KovvbojAppState>()
        && let Ok(mut e) = engine.lock()
    {
        let (path, codec) = s.workspace.next_recording("kovvboj");
        e.output_command = rustjay_core::OutputCommand::StartRecording {
            path: path.to_string_lossy().into_owned(),
            codec,
            audio_device: None,
        };
    }
}

/// Writes an egui screenshot as a PNG, making its folder.
#[cfg(feature = "api")]
fn save_png(path: &std::path::Path, image: &egui::ColorImage) {
    let [w, h] = image.resolution();
    let result = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .map_err(image::ImageError::IoError)
        .and_then(|()| {
            image::save_buffer(
                path,
                image.as_raw(),
                w as u32,
                h as u32,
                image::ExtendedColorType::Rgba8,
            )
        });
    match result {
        Ok(()) => log::info!("[Kovvboj] screenshot saved: {}", path.display()),
        Err(e) => log::error!("[Kovvboj] screenshot {}: {e}", path.display()),
    }
}
