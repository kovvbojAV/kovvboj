//! An output's REC button against the engine's recorder: a take starts when
//! REC is pressed, and one that ends on its own turns REC off and says so,
//! rather than starting another take every frame.

use rustjay_core::{EngineState, NotificationLevel};

/// One Recording output's REC. Not saved: a set that loads never starts
/// rolling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rec {
    #[default]
    Off,
    /// REC is pressed; the next frame starts a take.
    Armed,
    /// The take REC started is meant to be running.
    Rolling,
}

/// What an output's recorder does this frame.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Start,
    Stop,
    /// The take ended without STOP (the encoder quit): REC is now off.
    Lost,
    Keep,
}

impl Rec {
    /// REC shows as pressed.
    pub fn lit(self) -> bool {
        self != Rec::Off
    }

    /// Press or release REC. Pressing it while a take runs keeps that take.
    pub fn set(&mut self, on: bool) {
        if on != self.lit() {
            *self = if on { Rec::Armed } else { Rec::Off };
        }
    }

    /// `routed`: the output's type is Recording. `running`: the engine has a
    /// take for it.
    pub fn step(&mut self, routed: bool, running: bool) -> Step {
        match (routed && self.lit(), running, *self) {
            (false, true, _) => Step::Stop,
            (true, false, Rec::Armed) => Step::Start,
            (true, false, _) => {
                *self = Rec::Off;
                Step::Lost
            }
            // REC pressed while a take already runs (off and on again before
            // a frame): that take is this REC's.
            (true, true, Rec::Armed) => {
                *self = Rec::Rolling;
                Step::Keep
            }
            _ => Step::Keep,
        }
    }

    /// Settle a take that was just started: rolling, or REC off with the reason.
    pub fn started(&mut self, result: anyhow::Result<()>, name: &str, engine: &EngineState) {
        *self = match result {
            Ok(()) => Rec::Rolling,
            Err(e) => {
                log::error!("[Kovvboj] could not record {name}: {e}");
                alert(engine, format!("Couldn't record {name}: {e}"));
                Rec::Off
            }
        };
    }
}

/// Tell the user a take on `name` ended without STOP.
pub fn lost(name: &str, engine: &EngineState) {
    log::error!("[Kovvboj] the recording on {name} stopped on its own");
    alert(
        engine,
        format!(
            "Recording on {name} stopped without STOP; the log says why. Press REC to record \
             again."
        ),
    );
}

fn alert(engine: &EngineState, message: String) {
    let ten_s = std::time::Duration::from_secs(10);
    engine.notify(message, NotificationLevel::Error, ten_s);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// REC pressed again while its take still runs adopts the take, so a
    /// later failure is reported, not restarted.
    #[test]
    fn rec_pressed_over_a_running_take_adopts_it() {
        let mut rec = Rec::Rolling;
        rec.set(false);
        rec.set(true);
        assert_eq!(rec.step(true, true), Step::Keep);
        assert_eq!(rec.step(true, false), Step::Lost, "a silent restart");
    }

    /// A take the engine drops turns REC off once, and nothing restarts it.
    #[test]
    fn a_take_that_dies_is_not_started_again() {
        let mut rec = Rec::default();
        rec.set(true);
        assert_eq!(rec.step(true, false), Step::Start);
        rec.started(Ok(()), "Front", &EngineState::new());
        assert_eq!(rec.step(true, true), Step::Keep);
        // ffmpeg quits: the engine has no take any more.
        assert_eq!(rec.step(true, false), Step::Lost);
        assert!(!rec.lit(), "REC goes off");
        assert_eq!(rec.step(true, false), Step::Keep, "no new take");
    }

    /// A take that can't start turns REC off and says why, once.
    #[test]
    fn a_take_that_cannot_start_says_why_and_stops_trying() {
        let engine = EngineState::new();
        let mut rec = Rec::Armed;
        assert_eq!(rec.step(true, false), Step::Start);
        rec.started(Err(anyhow::anyhow!("no libx264")), "Front", &engine);
        assert_eq!(rec.step(true, false), Step::Keep, "no retry");
        let notes = engine.notifications.lock().unwrap();
        assert_eq!(notes.len(), 1);
        assert!(
            notes[0].message.contains("no libx264"),
            "{}",
            notes[0].message
        );
    }

    /// STOP stops a running take, and pressing REC again keeps the take it has.
    #[test]
    fn stop_stops_and_a_second_press_keeps_the_take() {
        let mut rec = Rec::Rolling;
        rec.set(true);
        assert_eq!(rec, Rec::Rolling);
        rec.set(false);
        assert_eq!(rec.step(true, true), Step::Stop);
        assert_eq!(rec.step(false, true), Step::Stop, "unrouted stops too");
    }
}
