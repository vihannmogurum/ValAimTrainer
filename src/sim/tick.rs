use std::hint::spin_loop;
use std::thread;
use std::time::{Duration, Instant};

pub const TICK_RATE_HZ: f64 = 128.0;
pub const TICK_DT_SEC: f64 = 1.0 / TICK_RATE_HZ;
pub const TICK_DT_F32: f32 = TICK_DT_SEC as f32;

/// Selectable FPS limiter presets for hybrid sleep-then-spin frame pacing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FpsCap {
    Uncapped,
    Fps144,
    Fps240,
    Fps300,
    Fps400,
}

impl FpsCap {
    #[must_use]
    pub const fn target_fps(self) -> Option<u32> {
        match self {
            Self::Uncapped => None,
            Self::Fps144 => Some(144),
            Self::Fps240 => Some(240),
            Self::Fps300 => Some(300),
            Self::Fps400 => Some(400),
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Uncapped => "Uncapped",
            Self::Fps144 => "144 FPS",
            Self::Fps240 => "240 FPS",
            Self::Fps300 => "300 FPS",
            Self::Fps400 => "400 FPS",
        }
    }
}

/// Fixed 128 Hz simulation accumulator with clamped frame delta and render interpolation alpha.
#[derive(Debug, Clone)]
pub struct FixedTickClock {
    pub tick_dt: f64,
    accumulator: f64,
    pub tick_count: u64,
    last_frame_instant: Instant,
}

impl FixedTickClock {
    #[must_use]
    pub fn new(tick_rate_hz: f64) -> Self {
        let hz = if tick_rate_hz > 1.0 {
            tick_rate_hz
        } else {
            TICK_RATE_HZ
        };
        Self {
            tick_dt: 1.0 / hz,
            accumulator: 0.0,
            tick_count: 0,
            last_frame_instant: Instant::now(),
        }
    }

    /// Advances the wall-clock delta (clamped to `0.10 s` to prevent spiral of death)
    /// and returns the number of 128 Hz simulation ticks to execute this frame.
    pub fn advance_frame(&mut self) -> (u32, f32) {
        let now = Instant::now();
        let raw_dt = (now - self.last_frame_instant).as_secs_f64();
        self.last_frame_instant = now;
        let clamped_dt = raw_dt.clamp(0.0, 0.10);
        self.accumulator += clamped_dt;

        let mut steps: u32 = 0;
        while self.accumulator >= self.tick_dt && steps < 16 {
            self.accumulator -= self.tick_dt;
            self.tick_count = self.tick_count.saturating_add(1);
            steps += 1;
        }

        let alpha = self.interpolation_alpha();
        (steps, alpha)
    }

    #[must_use]
    pub fn interpolation_alpha(&self) -> f32 {
        (self.accumulator / self.tick_dt).clamp(0.0, 1.0) as f32
    }
}

/// Hybrid sleep-then-spin FPS limiter:
/// Sleeps until `1.5 ms` before the frame deadline, then spin-yields with `std::hint::spin_loop()`
/// for flat 0.1% low frame times without pegging entry-level CPUs at 100%.
#[derive(Debug)]
pub struct HybridFramePacer {
    next_deadline: Instant,
    spin_margin: Duration,
}

impl Default for HybridFramePacer {
    fn default() -> Self {
        Self::new()
    }
}

impl HybridFramePacer {
    #[must_use]
    pub fn new() -> Self {
        Self {
            next_deadline: Instant::now(),
            spin_margin: Duration::from_micros(1500),
        }
    }

    pub fn reset(&mut self) {
        self.next_deadline = Instant::now();
    }

    pub fn pace(&mut self, cap: FpsCap) {
        let Some(fps) = cap.target_fps() else {
            self.next_deadline = Instant::now();
            return;
        };

        let frame_dur = Duration::from_nanos(1_000_000_000 / u64::from(fps));
        self.next_deadline += frame_dur;

        let now = Instant::now();
        if now > self.next_deadline + frame_dur {
            // Catch up cleanly after OS stall or alt-tab instead of rushing frames.
            self.next_deadline = now;
            return;
        }

        if let Some(remaining) = self.next_deadline.checked_duration_since(now)
            && remaining > self.spin_margin
        {
            thread::sleep(remaining - self.spin_margin);
        }

        while Instant::now() < self.next_deadline {
            spin_loop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_dt_matches_128_hz_constant() {
        assert!((TICK_DT_SEC - 0.007_812_5).abs() < 1e-12);
    }
}
