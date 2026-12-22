//! Mission time.
//!
//! APHELION uses a single integer time base: [`Tick`], one microsecond per
//! tick. Kernel, link, telemetry timestamps and fault records all use it.

/// Mission time in microseconds.
pub type Tick = u64;

/// Ticks per second (1 tick = 1 microsecond).
pub const TICKS_PER_SEC: Tick = 1_000_000;

/// Ticks per millisecond.
pub const TICKS_PER_MS: Tick = 1_000;

/// Convert milliseconds to ticks.
pub const fn ms_to_ticks(ms: u64) -> Tick {
    ms * TICKS_PER_MS
}

/// Convert ticks to whole milliseconds (truncating).
pub const fn ticks_to_ms(t: Tick) -> u64 {
    t / TICKS_PER_MS
}

/// Convert ticks to seconds as a float.
pub fn ticks_to_secs_f64(t: Tick) -> f64 {
    t as f64 / TICKS_PER_SEC as f64
}

/// Convert seconds to ticks, rounding to the nearest tick.
pub fn secs_to_ticks(s: f64) -> Tick {
    (s * TICKS_PER_SEC as f64).round() as Tick
}

/// Format mission time as `HH:MM:SS.mmm`.
pub fn format_mission_time(t: Tick) -> String {
    let total_ms = t / TICKS_PER_MS;
    let ms = total_ms % 1_000;
    let total_s = total_ms / 1_000;
    let s = total_s % 60;
    let m = (total_s / 60) % 60;
    let h = total_s / 3_600;
    format!("{h:02}:{m:02}:{s:02}.{ms:03}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions_roundtrip() {
        assert_eq!(ms_to_ticks(1), 1_000);
        assert_eq!(ticks_to_ms(1_500), 1);
        assert_eq!(ticks_to_secs_f64(TICKS_PER_SEC), 1.0);
        assert_eq!(secs_to_ticks(0.5), 500_000);
    }

    #[test]
    fn formats_mission_time() {
        assert_eq!(format_mission_time(0), "00:00:00.000");
        assert_eq!(format_mission_time(ms_to_ticks(1_234)), "00:00:01.234");
        assert_eq!(format_mission_time(ms_to_ticks(3_661_001)), "01:01:01.001");
    }
}
