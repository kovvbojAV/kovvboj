//! An output's sender (NDI, Syphon, Spout, V4L2), started and stopped by the
//! per-frame output reconcile. A start that fails is tried again once a
//! second, not every frame, and the user is told once, not once a frame
//! (#49): a missing NDI runtime used to stack a toast and a full library
//! search on the render thread every frame.

use rustjay_core::{EngineState, NotificationLevel};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long to wait before starting a sender that failed again.
const RETRY_INTERVAL: Duration = Duration::from_secs(1);

/// Senders whose start failed, by name, and when to try them again.
#[derive(Default)]
pub struct SenderRetry(HashMap<String, Instant>);

impl SenderRetry {
    /// Bring the sender `what` (say "NDI output kovvboj — Front") in line
    /// with whether its output wants it. `switch(true)` starts it,
    /// `switch(false)` stops it.
    pub fn reconcile(
        &mut self,
        what: &str,
        want: bool,
        running: bool,
        engine: &EngineState,
        switch: impl FnOnce(bool) -> anyhow::Result<()>,
    ) {
        if !want {
            // Wanted again later, it's tried at once and a failure is said.
            self.0.remove(what);
            if running {
                let _ = switch(false);
            }
            return;
        }
        if running || !self.due(what) {
            return;
        }
        let started = switch(true);
        self.settle(what, started, engine);
    }

    /// Whether to try starting `what` now: it hasn't failed, or a second
    /// has passed since it did.
    pub fn due(&self, what: &str) -> bool {
        self.0.get(what).is_none_or(|at| Instant::now() >= *at)
    }

    /// Settle a start of `what`: say it started, or why it didn't, once a run
    /// of failures. A failure after a pause in trying (the output was let go,
    /// or removed and made again) starts a new run.
    pub fn settle(&mut self, what: &str, started: anyhow::Result<()>, engine: &EngineState) {
        match started {
            Ok(()) => {
                self.0.remove(what);
                let three_s = Duration::from_secs(3);
                engine.notify(
                    format!("{what} started"),
                    NotificationLevel::Success,
                    three_s,
                );
            }
            Err(e) => {
                let new_run = self
                    .0
                    .get(what)
                    .is_none_or(|at| at.elapsed() > RETRY_INTERVAL);
                self.0
                    .insert(what.to_string(), Instant::now() + RETRY_INTERVAL);
                if new_run {
                    log::error!("[Kovvboj] {what} failed: {e}; trying again every second");
                    let why = format!("{what} failed: {e}");
                    engine.notify(why, NotificationLevel::Error, Duration::from_secs(8));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sender that can't start is tried once a second and said once; one
    /// wanted again after being let go is tried at once and said again.
    #[test]
    fn a_failing_sender_is_tried_once_a_second_and_said_once() {
        let engine = EngineState::new();
        let mut senders = SenderRetry::default();
        let what = "NDI output kovvboj — Front";
        let mut tries = 0;
        let mut frame = |senders: &mut SenderRetry, want: bool| {
            senders.reconcile(what, want, false, &engine, |_| {
                tries += 1;
                Err(anyhow::anyhow!("no NDI runtime"))
            });
        };
        for _ in 0..60 {
            frame(&mut senders, true);
        }
        // A second later.
        senders.0.insert(what.to_string(), Instant::now());
        frame(&mut senders, true);
        frame(&mut senders, false);
        frame(&mut senders, true);
        assert_eq!(tries, 3, "tried every frame");
        let notes = engine.notifications.lock().unwrap();
        assert_eq!(notes.len(), 2, "one notice a failure, not one a frame");
        assert!(
            notes[0].message.contains("no NDI runtime"),
            "{}",
            notes[0].message
        );
    }

    /// A failure after a pause in trying (a lighting output removed and made
    /// again, say) is said again.
    #[test]
    fn a_failure_after_a_pause_is_said_again() {
        let engine = EngineState::new();
        let mut senders = SenderRetry::default();
        let what = "Art-Net output Rig";
        let fail = || Err(anyhow::anyhow!("port 6454 in use"));
        senders.settle(what, fail(), &engine);
        senders.settle(what, fail(), &engine);
        senders
            .0
            .insert(what.into(), Instant::now() - 2 * RETRY_INTERVAL);
        senders.settle(what, fail(), &engine);
        assert_eq!(engine.notifications.lock().unwrap().len(), 2);
    }

    /// A running sender no longer wanted is stopped; one that starts says so.
    #[test]
    fn a_sender_starts_and_stops_with_its_output() {
        let engine = EngineState::new();
        let mut senders = SenderRetry::default();
        let mut switched = Vec::new();
        senders.reconcile("Syphon output A", true, false, &engine, |on| {
            switched.push(on);
            Ok(())
        });
        senders.reconcile("Syphon output A", true, true, &engine, |on| {
            switched.push(on);
            Ok(())
        });
        senders.reconcile("Syphon output A", false, true, &engine, |on| {
            switched.push(on);
            Ok(())
        });
        assert_eq!(switched, [true, false]);
        assert_eq!(engine.notifications.lock().unwrap().len(), 1);
    }
}
