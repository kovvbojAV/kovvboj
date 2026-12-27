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

/// Which sender: whose (`"projector"`, `"headless"`, `"lighting"`), its kind
/// (`"NDI"`, `"sACN"`, …) and the output's place in its list, or a lighting
/// output's sampler. Never the output's name: outputs share names (every new
/// projector is "Projector"), and one output must not reset another's retry.
pub type Key = (&'static str, &'static str, u64);

/// Senders whose start failed, and when to try each again.
#[derive(Default)]
pub struct SenderRetry(HashMap<Key, Instant>);

impl SenderRetry {
    /// Bring one sender in line with whether its output wants it and whether
    /// it's running. `name` is for notices. `switch(true)` starts it, `switch(false)` stops it.
    pub fn reconcile(
        &mut self,
        key: Key,
        name: &str,
        (want, running): (bool, bool),
        engine: &EngineState,
        switch: impl FnOnce(bool) -> anyhow::Result<()>,
    ) {
        if !want {
            // Wanted again later, it's tried at once and a failure is said.
            self.forget(key);
            if running {
                let _ = switch(false);
            }
            return;
        }
        if running || !self.due(key) {
            return;
        }
        let started = switch(true);
        self.settle(key, name, started, engine);
    }

    /// Whether to try starting `key` now: it hasn't failed, or a second has
    /// passed since it did.
    pub fn due(&self, key: Key) -> bool {
        self.0.get(&key).is_none_or(|at| Instant::now() >= *at)
    }

    /// Settle a start: say it started, or why it didn't. Every failure is
    /// logged; the user is told once a run of them. A failure after a pause
    /// in trying starts a new run.
    pub fn settle(
        &mut self,
        key: Key,
        name: &str,
        started: anyhow::Result<()>,
        engine: &EngineState,
    ) {
        let kind = key.1;
        match started {
            Ok(()) => {
                self.0.remove(&key);
                let three_s = Duration::from_secs(3);
                let said = format!("{kind} output started: {name}");
                engine.notify(said, NotificationLevel::Success, three_s);
            }
            Err(e) => {
                log::warn!("[Kovvboj] {kind} output {name} failed: {e}");
                let new_run = self
                    .0
                    .get(&key)
                    .is_none_or(|at| at.elapsed() > RETRY_INTERVAL);
                self.0.insert(key, Instant::now() + RETRY_INTERVAL);
                if new_run {
                    let why = format!("{kind} output failed: {e}");
                    engine.notify(why, NotificationLevel::Error, Duration::from_secs(8));
                }
            }
        }
    }

    /// Drop what's known about `key`: its output let the sender go.
    pub fn forget(&mut self, key: Key) {
        self.0.remove(&key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fail() -> anyhow::Result<()> {
        Err(anyhow::anyhow!("no NDI runtime"))
    }

    /// A sender that can't start is tried once a second and said once; one
    /// wanted again after being let go is tried at once and said again.
    #[test]
    fn a_failing_sender_is_tried_once_a_second_and_said_once() {
        let engine = EngineState::new();
        let mut senders = SenderRetry::default();
        let key = ("projector", "NDI", 1);
        let mut tries = 0;
        let mut frame = |senders: &mut SenderRetry, want: bool| {
            senders.reconcile(key, "kovvboj — Projector", (want, false), &engine, |_| {
                tries += 1;
                fail()
            });
        };
        for _ in 0..60 {
            frame(&mut senders, true);
        }
        // A second later.
        senders.0.insert(key, Instant::now());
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

    /// Two outputs with the same name (every new projector is "Projector"):
    /// one that doesn't want NDI leaves the other's retry alone.
    #[test]
    fn outputs_with_one_name_keep_their_own_retry() {
        let engine = EngineState::new();
        let mut senders = SenderRetry::default();
        let name = "kovvboj — Projector";
        let mut tries = 0;
        for _ in 0..60 {
            senders.reconcile(
                ("projector", "NDI", 0),
                name,
                (false, false),
                &engine,
                |_| Ok(()),
            );
            senders.reconcile(
                ("projector", "NDI", 1),
                name,
                (true, false),
                &engine,
                |_| {
                    tries += 1;
                    fail()
                },
            );
        }
        assert_eq!(tries, 1, "another output reset this one's retry");
        assert_eq!(engine.notifications.lock().unwrap().len(), 1);
    }

    /// A failure after a pause in trying is said again.
    #[test]
    fn a_failure_after_a_pause_is_said_again() {
        let engine = EngineState::new();
        let mut senders = SenderRetry::default();
        let key = ("lighting", "Art-Net", 7);
        senders.settle(key, "Rig", fail(), &engine);
        senders.settle(key, "Rig", fail(), &engine);
        senders.0.insert(key, Instant::now() - 2 * RETRY_INTERVAL);
        senders.settle(key, "Rig", fail(), &engine);
        assert_eq!(engine.notifications.lock().unwrap().len(), 2);
    }

    /// A running sender no longer wanted is stopped; one that starts says so.
    #[test]
    fn a_sender_starts_and_stops_with_its_output() {
        let engine = EngineState::new();
        let mut senders = SenderRetry::default();
        let key = ("headless", "Syphon", 0);
        let mut switched = Vec::new();
        for (want, running) in [(true, false), (true, true), (false, true)] {
            senders.reconcile(key, "A", (want, running), &engine, |on| {
                switched.push(on);
                Ok(())
            });
        }
        assert_eq!(switched, [true, false]);
        let notes = engine.notifications.lock().unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].message, "Syphon output started: A");
    }
}
