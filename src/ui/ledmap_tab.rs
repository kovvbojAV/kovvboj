//! LED calibration tab — flash a strip, recover per-LED positions from the
//! webcam, export `ledmap.json`.
//!
//! Self-contained: owns its own sACN sender (`rustjay-lighting`) and webcam
//! (`rustjay-io`), so it doesn't touch engine I/O. The per-frame loop lives in
//! [`LedMapTab::pump`]; the calibration logic is `rustjay-ledmap`. See
//! `crates/rustjay-ledmap/DESIGN.md`.

use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rustjay_engine::prelude::*;
use rustjay_io::{WebcamCapture, WebcamFrame};
use rustjay_ledmap::{CalibrationSession, SequentialCalibrator};
use rustjay_lighting::{Dest, DmxSender, SacnTransport};

/// A live calibration run. Bundled behind a `Mutex` in the tab so the tab type
/// stays `Send + Sync` (the webcam `Receiver` is `!Sync` on its own).
struct Run {
    dmx: DmxSender,
    _cam: Option<WebcamCapture>, // kept alive; dropping it stops capture
    rx: Receiver<WebcamFrame>,
    session: CalibrationSession,
    started: Instant,
    /// When its window last drew it, which is what advances it.
    pumped: Instant,
}

const CALIBRATING: &str = "Calibrating…";

/// How long a run goes undrawn before it stops itself. See [`LedMapTab::began`].
const UNATTENDED: Duration = Duration::from_secs(1);

/// End a run: blackout, and let its universes go back to the lighting outputs.
fn halt(run: &mut Option<Run>, universes: &Mutex<Vec<u16>>) -> Option<Run> {
    let run = run.take();
    if let Some(run) = &run {
        run.dmx.submit(run.session.blackout());
    }
    universes.lock().unwrap().clear();
    run
}

/// Calibration tab state: config + the optional live run.
pub struct LedMapTab {
    led_count: u32,
    start_universe: u16,
    start_channel: u16,
    order: String,
    on_level: u8,
    threshold: u8,
    hold_frames: u32,
    camera_index: usize,
    priority: u8,
    out_path: String,

    status: String,
    saved_path: Option<String>,

    run: Arc<Mutex<Option<Run>>>,
    /// The universes a running calibration flashes, empty when idle. Shared
    /// with the lighting outputs, which leave them to it.
    universes: Arc<Mutex<Vec<u16>>>,
}

impl Default for LedMapTab {
    fn default() -> Self {
        Self {
            led_count: 50,
            start_universe: 1,
            start_channel: 1,
            order: "GRB".into(),
            on_level: 255,
            threshold: 64,
            hold_frames: 6,
            camera_index: 0,
            priority: 100,
            out_path: "./ledmap.json".into(),
            status: "Idle".into(),
            saved_path: None,
            run: Arc::default(),
            universes: Arc::default(),
        }
    }
}

impl LedMapTab {
    pub fn new() -> Self {
        Self::default()
    }

    /// Spin up the sACN sender + webcam and begin a sequential flash.
    fn start(&mut self) {
        let transport = match SacnTransport::new(Dest::Multicast, self.priority, "rustjay-ledmap") {
            Ok(t) => t,
            Err(e) => {
                self.status = format!("sACN error: {e}");
                return;
            }
        };
        let dmx = DmxSender::spawn(Box::new(transport), 44.0);

        // ponytail: opens its own camera — clashes with the engine's webcam
        // input if that's already live. Tap the engine input texture instead
        // when this graduates from a calibration-only mode.
        let mut cam = match WebcamCapture::new(self.camera_index, 1280, 720, 30) {
            Ok(c) => c,
            Err(e) => {
                self.status = format!("camera error: {e}");
                return;
            }
        };
        let rx = match cam.start() {
            Ok(rx) => rx,
            Err(e) => {
                self.status = format!("camera start error: {e}");
                return;
            }
        };

        let cal = SequentialCalibrator::new(
            self.led_count,
            self.order.clone(),
            self.start_universe,
            self.start_channel,
            self.on_level,
            self.threshold,
        );
        // Subtract an ambient reference (LEDs held off first) so static room
        // lights don't dominate detection — matches ledmap-studio.
        let session = CalibrationSession::with_background_subtraction(cal, self.hold_frames);
        *self.run.lock().unwrap() = Some(Run {
            dmx,
            _cam: Some(cam),
            rx,
            session,
            started: Instant::now(),
            pumped: Instant::now(),
        });
        self.began();
        self.saved_path = None;
        self.status = CALIBRATING.into();
    }

    /// A run with no camera that sends nowhere, for tests of what stops it.
    #[cfg(all(test, feature = "projection"))]
    pub(crate) fn start_offline(&mut self) {
        struct Nowhere;
        impl rustjay_lighting::DmxTransport for Nowhere {
            fn send(&mut self, _: &rustjay_lighting::DmxFrame) {}
        }
        let cal = SequentialCalibrator::new(
            self.led_count,
            self.order.clone(),
            self.start_universe,
            self.start_channel,
            self.on_level,
            self.threshold,
        );
        *self.run.lock().unwrap() = Some(Run {
            dmx: DmxSender::spawn(Box::new(Nowhere), 44.0),
            _cam: None,
            rx: std::sync::mpsc::channel().1,
            session: CalibrationSession::with_background_subtraction(cal, self.hold_frames),
            started: Instant::now(),
            pumped: Instant::now(),
        });
        self.began();
    }

    /// A run has begun: claim its universes from the lighting outputs, and
    /// see that it's still drawn. A run only advances while its window draws
    /// it, and a window can stop being drawn where the shell can't see:
    /// macOS hides the control window when it's closed, and the shell isn't
    /// drawn at all (#63). That left one LED lit and its universes held, so a
    /// run undrawn for [`UNATTENDED`] stops itself.
    /// ponytail: a watcher thread a run; it ends with the run.
    fn began(&mut self) {
        *self.universes.lock().unwrap() = self.run_universes();
        let (run, universes) = (Arc::clone(&self.run), Arc::clone(&self.universes));
        let started = run.lock().unwrap().as_ref().map(|r| r.started);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(UNATTENDED / 4);
                let mut guard = run.lock().unwrap();
                match guard.as_ref() {
                    Some(r) if Some(r.started) == started => {
                        if r.pumped.elapsed() > UNATTENDED {
                            halt(&mut guard, &universes);
                            log::warn!("[LED] calibration undrawn for {UNATTENDED:?}: stopped");
                            return;
                        }
                    }
                    // Stopped, or a new run with its own watcher.
                    _ => return,
                }
            }
        });
    }

    /// The universes a running calibration flashes, empty when idle: shared,
    /// so a run that stops itself lets them go without the shell drawing.
    #[cfg(feature = "projection")]
    pub(crate) fn universes(&self) -> Arc<Mutex<Vec<u16>>> {
        Arc::clone(&self.universes)
    }

    /// The universes a run started now would flash.
    fn run_universes(&self) -> Vec<u16> {
        let mut universes: Vec<u16> = rustjay_lighting::segment_spans(
            "",
            "",
            self.start_universe,
            self.start_channel,
            self.order.len().max(1),
            self.led_count as usize,
        )
        .iter()
        .map(|span| span.universe)
        .collect();
        universes.dedup();
        universes
    }

    /// Stop and blackout the strip without exporting. A no-op when idle, so
    /// closing the window does not overwrite a finished run's status.
    pub(crate) fn stop(&mut self) {
        if halt(&mut self.run.lock().unwrap(), &self.universes).is_some() {
            self.status = "Stopped".into();
        }
    }

    /// One render-frame step: drain to the newest webcam frame, tick the
    /// session, drive the result. Returns `(step, total, done, capturing_reference)`.
    fn pump(&self) -> (u32, u32, bool, bool) {
        let mut guard = self.run.lock().unwrap();
        let Some(run) = guard.as_mut() else {
            return (0, 0, false, false);
        };
        run.pumped = Instant::now();

        // Skip stale frames; only the most recent matters.
        let mut newest: Option<WebcamFrame> = None;
        while let Ok(f) = run.rx.try_recv() {
            newest = Some(f);
        }

        let luma_buf = newest.as_ref().map(|f| bgra_to_luma(&f.data));
        let luma = match (&luma_buf, &newest) {
            (Some(buf), Some(f)) => Some((buf.as_slice(), f.width as usize, f.height as usize)),
            _ => None,
        };

        let tick = run.session.tick(luma);
        run.dmx.submit(tick.frame);
        (tick.step, tick.total, tick.done, tick.capturing_reference)
    }

    /// Blackout, export the map, and clear the run.
    fn finish_and_save(&mut self) {
        let map = {
            let mut guard = self.run.lock().unwrap();
            halt(&mut guard, &self.universes).map(|run| run.session.finish(now_stamp()))
        };
        if let Some(map) = map {
            match map.save(&self.out_path) {
                Ok(()) => {
                    self.saved_path = Some(self.out_path.clone());
                    self.status = format!("Done — {} LEDs mapped", map.leds.len());
                }
                Err(e) => self.status = format!("save error: {e}"),
            }
        }
    }
}

impl AnyEguiTab for LedMapTab {
    fn name(&self) -> &str {
        "LED Map"
    }

    fn draw(&mut self, ui: &mut egui::Ui, _app: &mut dyn std::any::Any, _engine: &mut EngineState) {
        if self.status == CALIBRATING && self.run.lock().unwrap().is_none() {
            self.status = "Stopped: it wasn't drawn for a second".into();
        }
        ui.heading("LED Calibration");
        ui.label(
            egui::RichText::new("Flash a strip, capture per-LED positions, export ledmap.json")
                .size(11.0)
                .weak(),
        );
        ui.separator();

        let running = self.run.lock().unwrap().is_some();

        if !running {
            egui::Grid::new("ledmap_cfg").num_columns(2).show(ui, |ui| {
                ui.label("LED count");
                ui.add(egui::DragValue::new(&mut self.led_count).range(1..=20000));
                ui.end_row();
                ui.label("Start universe");
                ui.add(egui::DragValue::new(&mut self.start_universe).range(1..=63999));
                ui.end_row();
                ui.label("Start channel");
                ui.add(egui::DragValue::new(&mut self.start_channel).range(1..=512));
                ui.end_row();
                ui.label("Color order");
                ui.text_edit_singleline(&mut self.order);
                ui.end_row();
                ui.label("On level");
                ui.add(egui::DragValue::new(&mut self.on_level));
                ui.end_row();
                ui.label("Detect threshold");
                ui.add(egui::Slider::new(&mut self.threshold, 0..=255));
                ui.end_row();
                ui.label("Hold frames");
                ui.add(egui::DragValue::new(&mut self.hold_frames).range(1..=60));
                ui.end_row();
                ui.label("Camera index");
                ui.add(egui::DragValue::new(&mut self.camera_index).range(0..=16));
                ui.end_row();
                ui.label("sACN priority");
                ui.add(egui::Slider::new(&mut self.priority, 0..=200));
                ui.end_row();
                ui.label("Output file");
                ui.text_edit_singleline(&mut self.out_path);
                ui.end_row();
            });
            ui.add_space(8.0);
            if super::icons::icon_text_button(
                ui,
                super::icons::Icon::Play,
                "Start calibration",
                egui::Vec2::ZERO,
            )
            .clicked()
            {
                self.start();
            }
        } else {
            let (step, total, done, capturing_ref) = self.pump();
            let frac = if total > 0 {
                step as f32 / total as f32
            } else {
                0.0
            };
            let label = if capturing_ref {
                "Hold still — capturing reference…".to_string()
            } else {
                format!("LED {step} / {total}")
            };
            ui.add(egui::ProgressBar::new(frac).text(label));
            ui.add_space(8.0);
            if super::icons::icon_text_button(
                ui,
                super::icons::Icon::Stop,
                "Stop",
                egui::Vec2::ZERO,
            )
            .clicked()
            {
                self.stop();
            }
            if done {
                self.finish_and_save();
            }
            // Keep the capture/drive loop ticking while a run is active.
            ui.ctx().request_repaint();
        }

        ui.add_space(8.0);
        ui.label(&self.status);
        if let Some(p) = &self.saved_path {
            ui.label(egui::RichText::new(format!("Saved → {p}")).color(egui::Color32::GREEN));
            ui.label(
                egui::RichText::new(
                    "Load it under STAGE → Lighting, then turn the strip on in OUTPUT.",
                )
                .size(11.0)
                .weak(),
            );
        }
    }
}

/// BGRA8 → Rec.601 luma. Weights 77/150/29 sum to 256 (shift by 8).
fn bgra_to_luma(bgra: &[u8]) -> Vec<u8> {
    bgra.as_chunks::<4>()
        .0
        .iter()
        .map(|p| {
            let (b, g, r) = (p[0] as u32, p[1] as u32, p[2] as u32);
            ((r * 77 + g * 150 + b * 29) >> 8) as u8
        })
        .collect()
}

/// Free-form capture timestamp — Unix seconds. `ledmap.json` treats it as an
/// opaque string, so no date crate needed.
fn now_stamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    secs.to_string()
}

#[cfg(all(test, feature = "projection"))]
mod tests {
    use super::*;

    /// The bug (#63): macOS hides the control window when it's closed, and
    /// the shell isn't drawn, so a run neither advanced nor stopped. One LED
    /// stayed lit, and the lighting outputs left its universes dark. A run
    /// nothing draws now stops itself and lets its universes go.
    #[test]
    fn a_run_nothing_draws_stops_itself_and_lets_its_universes_go() {
        let mut tab = LedMapTab::default();
        tab.start_offline();
        let universes = tab.universes();
        assert!(
            !universes.lock().unwrap().is_empty(),
            "a run holds its universes"
        );
        // Drawn every 100 ms for longer than it may go undrawn, it runs on.
        let drawn = Instant::now();
        while drawn.elapsed() < UNATTENDED * 3 / 2 {
            tab.pump();
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(tab.run.lock().unwrap().is_some(), "drawn, it runs on");
        std::thread::sleep(UNATTENDED * 2);
        assert!(tab.run.lock().unwrap().is_none(), "undrawn, it stops");
        assert!(
            universes.lock().unwrap().is_empty(),
            "and lets its universes go"
        );
    }
}
