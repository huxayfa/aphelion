//! Sensor input abstraction.
//!
//! The only implementation here is explicitly a simulator: it produces a
//! deterministic, bounded waveform. Real hardware drivers implement [`Sensor`]
//! without changing consumers.

use crate::HalError;
use aphelion_core::rng::SimRng;
use aphelion_core::time::Tick;

/// One sensor reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SensorSample {
    pub channel: u16,
    /// Raw signed value in the sensor's documented range.
    pub value: i32,
    pub timestamp: Tick,
}

/// A source of sensor samples.
pub trait Sensor: Send {
    fn sample(&mut self, now: Tick) -> Result<SensorSample, HalError>;
}

/// Deterministic simulated sensor: a triangle wave plus bounded noise.
#[derive(Debug)]
pub struct SimulatedSensor {
    channel: u16,
    period: u64,
    amplitude: i32,
    rng: SimRng,
    phase: u64,
}

impl SimulatedSensor {
    /// `period` is the triangle period in ticks, `amplitude` the peak value.
    pub fn new(channel: u16, period: Tick, amplitude: i32, seed: u64) -> Self {
        assert!(period > 0, "sensor period must be positive");
        assert!(amplitude > 0, "sensor amplitude must be positive");
        Self {
            channel,
            period,
            amplitude,
            rng: SimRng::new(seed),
            phase: 0,
        }
    }
}

impl Sensor for SimulatedSensor {
    fn sample(&mut self, now: Tick) -> Result<SensorSample, HalError> {
        self.phase = now % self.period;
        let half = self.period / 2;
        let triangle = if self.phase < half {
            (self.phase as i64 * self.amplitude as i64 / half.max(1) as i64) as i32
        } else {
            ((self.period - self.phase) as i64 * self.amplitude as i64 / half.max(1) as i64) as i32
        };
        let noise = (self.rng.range(0, 11) as i32) - 5;
        Ok(SensorSample {
            channel: self.channel,
            value: (triangle + noise).clamp(-self.amplitude, self.amplitude),
            timestamp: now,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_are_deterministic_and_bounded() {
        let mut a = SimulatedSensor::new(1, 1_000, 100, 7);
        let mut b = SimulatedSensor::new(1, 1_000, 100, 7);
        for t in (0..10_000).step_by(37) {
            let sa = a.sample(t).unwrap();
            let sb = b.sample(t).unwrap();
            assert_eq!(sa, sb);
            assert!(sa.value.abs() <= 100);
            assert_eq!(sa.timestamp, t);
            assert_eq!(sa.channel, 1);
        }
    }

    #[test]
    fn different_seeds_differ() {
        let mut a = SimulatedSensor::new(1, 1_000, 100, 1);
        let mut b = SimulatedSensor::new(1, 1_000, 100, 2);
        let va: Vec<i32> = (0..20).map(|t| a.sample(t).unwrap().value).collect();
        let vb: Vec<i32> = (0..20).map(|t| b.sample(t).unwrap().value).collect();
        assert_ne!(va, vb);
    }
}
