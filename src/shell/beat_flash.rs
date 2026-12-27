//! The top bar's BPM flash: which beat it follows, and its free-running ramp.

/// Move the tempo flash on by one frame, restarting the cycle on a beat.
///
/// Accumulating beats deriving the phase from elapsed time × tempo: the derived
/// form jumps whenever the BPM changes — further the longer the app has run —
/// which made a single tap send the flash haywire.
pub(super) fn advance_beat_phase(phase: f32, dt: f32, bpm: f32, beat: bool) -> f32 {
    if beat {
        return 0.0;
    }
    if bpm <= 0.0 {
        return phase;
    }
    (phase + dt * bpm / 60.0).fract()
}

/// The BPM label's flash, 1 on the beat fading to 0 by a quarter of it: on
/// the steady clock's phase when there is one, else on `free`, the
/// tap-reset ramp. The engine reports no steady clock as NaN (ProDJ with no
/// master, Link before its first tempo), which turned the label black.
pub(super) fn beat_flash(stable: f32, free: f32) -> f32 {
    let phase = if stable.is_finite() { stable } else { free };
    (1.0 - phase * 4.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The flash follows the steady clock, and free-runs with none: the
    /// engine's NaN for "no steady clock" made it NaN and the label black.
    #[test]
    fn the_bpm_flash_follows_a_steady_clock_or_free_runs() {
        assert_eq!(beat_flash(0.0, 0.6), 1.0, "on a steady clock's beat");
        assert_eq!(beat_flash(0.5, 0.0), 0.0, "between its beats");
        assert_eq!(
            beat_flash(f32::NAN, 0.0),
            1.0,
            "no steady clock: the free ramp's beat"
        );
        assert_eq!(beat_flash(f32::NAN, 0.6), 0.0);
    }

    #[test]
    fn a_beat_restarts_the_cycle() {
        assert_eq!(advance_beat_phase(0.73, 0.016, 120.0, true), 0.0);
    }

    #[test]
    fn it_advances_a_beat_per_beat() {
        // 120 BPM is half a second a beat, so a quarter second is half a cycle.
        let mut phase = 0.0;
        for _ in 0..25 {
            phase = advance_beat_phase(phase, 0.01, 120.0, false);
        }
        assert!((phase - 0.5).abs() < 0.01, "phase was {phase}");
    }

    /// The bug: deriving the phase from elapsed time × tempo moved the flash to
    /// an unrelated point in the bar whenever the tempo changed. Accumulating
    /// changes the rate and leaves the position alone.
    #[test]
    fn a_tempo_change_does_not_move_the_phase() {
        let phase = 0.4;
        let slow = advance_beat_phase(phase, 0.016, 60.0, false);
        let fast = advance_beat_phase(phase, 0.016, 180.0, false);
        assert!(slow > phase && fast > phase, "both move forward");
        assert!(fast - phase > slow - phase, "faster tempo moves further");
        assert!(fast < 0.5, "but neither jumps across the bar: {fast}");
    }

    #[test]
    fn a_stopped_clock_leaves_it_where_it_is() {
        assert_eq!(advance_beat_phase(0.31, 0.016, 0.0, false), 0.31);
    }
}
