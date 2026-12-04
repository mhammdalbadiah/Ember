//! A turntable's motor: the record (and Cassette's reels) speed up when a
//! song plays and coast to a stop when it pauses, instead of starting and
//! stopping dead.
//!
//! The turn is kept as "milliseconds of playing", so at full speed it moves
//! exactly with the clock. Speed eases towards its target exponentially;
//! everything is worked out in closed form from the last change, so the
//! motion is the same however often (or rarely) frames are drawn.

use std::time::Instant;

/// How quickly the motor reaches its speed: about 95% after three of these.
const SPIN_UP: f64 = 0.16;
/// How long the record coasts: gentler than spinning up, like a real deck.
const SPIN_DOWN: f64 = 0.28;
/// Below this speed the record counts as stopped.
const REST: f64 = 0.004;

#[derive(Debug, Clone, Copy)]
pub struct Spin {
    /// The turn when the speed target last changed, in ms of playing.
    phase: f64,
    /// Speed then, where 1 is real time.
    speed: f64,
    /// What the speed eases to.
    target: f64,
    since: Instant,
}

impl Default for Spin {
    fn default() -> Self {
        Self {
            phase: 0.0,
            speed: 0.0,
            target: 0.0,
            since: Instant::now(),
        }
    }
}

impl Spin {
    /// Start or stop the motor. Does nothing if it's already doing that.
    pub fn follow(&mut self, running: bool, now: Instant) {
        let target = if running { 1.0 } else { 0.0 };
        if target == self.target {
            return;
        }
        self.phase = self.turn_f64(now);
        self.speed = self.speed_at(now);
        self.target = target;
        self.since = now;
    }

    /// How far the record has turned, in milliseconds of playing.
    pub fn turn(&self, now: Instant) -> u32 {
        (self.turn_f64(now).max(0.0) as u64 % u64::from(u32::MAX)) as u32
    }

    /// Whether the record still moves (playing, or coasting to a stop).
    pub fn is_moving(&self, now: Instant) -> bool {
        self.target > 0.0 || self.speed_at(now) > REST
    }

    /// Whether the speed is still changing.
    pub fn is_settling(&self, now: Instant) -> bool {
        (self.speed_at(now) - self.target).abs() > REST
    }

    /// At full speed: how long until the turn reaches the next multiple
    /// of `step_ms`, so a frame can be drawn the moment the picture
    /// changes. `None` while the speed is still changing.
    pub fn until_step(&self, now: Instant, step_ms: f64) -> Option<std::time::Duration> {
        if self.target < 1.0 || self.is_settling(now) || step_ms <= 0.0 {
            return None;
        }
        let turn = self.turn_f64(now);
        let next = ((turn / step_ms).floor() + 1.0) * step_ms;
        // Speed is 1 here, so turn milliseconds are clock milliseconds.
        Some(std::time::Duration::from_secs_f64(
            (next - turn).max(0.5) / 1000.0,
        ))
    }

    fn tau(&self) -> f64 {
        if self.target > self.speed {
            SPIN_UP
        } else {
            SPIN_DOWN
        }
    }

    fn elapsed(&self, now: Instant) -> f64 {
        now.saturating_duration_since(self.since).as_secs_f64()
    }

    fn speed_at(&self, now: Instant) -> f64 {
        let decay = (-self.elapsed(now) / self.tau()).exp();
        self.target + (self.speed - self.target) * decay
    }

    fn turn_f64(&self, now: Instant) -> f64 {
        let t = self.elapsed(now);
        let tau = self.tau();
        // ∫ speed dt, in seconds of turning, as milliseconds.
        let secs = self.target * t + (self.speed - self.target) * tau * (1.0 - (-t / tau).exp());
        self.phase + secs * 1000.0
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// Long enough for the motor to settle either way.
    const SETTLE: Duration = Duration::from_secs(3);

    #[test]
    fn spins_up_runs_with_the_clock_and_coasts_to_a_stop() {
        let t0 = Instant::now();
        let mut spin = Spin::default();
        assert!(!spin.is_moving(t0));
        spin.follow(true, t0);
        assert!(spin.is_settling(t0));
        // Slower than the clock while spinning up...
        assert!(spin.turn(t0 + Duration::from_millis(200)) < 200);
        // ...then exactly with it.
        let a = spin.turn(t0 + SETTLE);
        let b = spin.turn(t0 + SETTLE + Duration::from_millis(500));
        assert!((i64::from(b - a) - 500).abs() <= 1, "{a} {b}");
        assert!(!spin.is_settling(t0 + SETTLE));

        let t1 = t0 + SETTLE + Duration::from_secs(1);
        spin.follow(false, t1);
        assert!(spin.is_moving(t1 + Duration::from_millis(100)));
        let coast = spin.turn(t1 + SETTLE) - spin.turn(t1);
        // Coasts about SPIN_DOWN seconds' worth, then stops.
        assert!((200..400).contains(&coast), "{coast}");
        assert!(!spin.is_moving(t1 + SETTLE));
        assert_eq!(
            spin.turn(t1 + SETTLE),
            spin.turn(t1 + SETTLE + Duration::from_secs(5))
        );
    }

    #[test]
    fn repeated_follow_changes_nothing() {
        let t0 = Instant::now();
        let mut spin = Spin::default();
        spin.follow(true, t0);
        let before = spin.turn(t0 + Duration::from_secs(1));
        spin.follow(true, t0 + Duration::from_millis(500));
        assert_eq!(spin.turn(t0 + Duration::from_secs(1)), before);
    }
}
