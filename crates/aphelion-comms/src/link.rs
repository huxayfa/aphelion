//! Seeded unreliable link model.
//!
//! Models a one-way space link between the onboard platform and the ground
//! station: propagation delay with optional jitter, random loss, duplication,
//! bit corruption, scheduled outage windows, and a bounded number of
//! in-flight messages. Everything is driven by [`SimRng`], so a run is fully
//! reproducible from `(config, seed)`.
//!
//! Outage semantics: a send inside an outage window is dropped; messages
//! already in flight are still delivered (the link went down after they were
//! transmitted).

use aphelion_core::rng::SimRng;
use aphelion_core::time::Tick;
use std::collections::BTreeMap;

/// Link model configuration.
#[derive(Clone, Debug)]
pub struct LinkConfig {
    /// Base one-way delay.
    pub delay: Tick,
    /// Additional uniform delay in `[0, jitter]`.
    pub jitter: Tick,
    /// Probability a sent frame is lost.
    pub loss_rate: f64,
    /// Probability a sent frame is duplicated.
    pub duplicate_rate: f64,
    /// Probability a sent frame is corrupted (one bit flipped).
    pub corruption_rate: f64,
    /// Seed for all link randomness.
    pub seed: u64,
    /// Maximum messages in flight before sends are dropped.
    pub max_in_flight: usize,
}

impl Default for LinkConfig {
    fn default() -> Self {
        Self {
            delay: aphelion_core::time::ms_to_ticks(2),
            jitter: 0,
            loss_rate: 0.0,
            duplicate_rate: 0.0,
            corruption_rate: 0.0,
            seed: 1,
            max_in_flight: 4096,
        }
    }
}

/// Cumulative link counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkStats {
    pub sent: u64,
    pub queued: u64,
    pub delivered: u64,
    pub lost: u64,
    pub duplicated: u64,
    pub corrupted: u64,
    pub dropped_link_down: u64,
    pub dropped_capacity: u64,
    pub bytes_sent: u64,
    pub bytes_delivered: u64,
    pub outages: u64,
    pub max_in_flight: usize,
}

/// Result of a send attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendOutcome {
    /// Accepted into the link and scheduled for delivery.
    Queued,
    /// Accepted by the sender but dropped by modeled loss.
    Lost,
    /// Dropped because the link was in an outage window.
    DroppedLinkDown,
    /// Dropped because the in-flight capacity was exhausted.
    DroppedCapacity,
}

/// A deterministic, unreliable one-way link.
#[derive(Debug)]
pub struct SimulatedLink {
    config: LinkConfig,
    rng: SimRng,
    in_flight: BTreeMap<(Tick, u64), Vec<u8>>,
    order: u64,
    outages: Vec<(Tick, Tick)>,
    stats: LinkStats,
}

impl SimulatedLink {
    pub fn new(config: LinkConfig) -> Self {
        assert!(config.max_in_flight > 0, "max_in_flight must be positive");
        Self {
            rng: SimRng::new(config.seed),
            config,
            in_flight: BTreeMap::new(),
            order: 0,
            outages: Vec::new(),
            stats: LinkStats::default(),
        }
    }

    /// Schedule an outage over `[start, end)`.
    pub fn schedule_outage(&mut self, start: Tick, end: Tick) {
        assert!(start < end, "outage must have positive duration");
        self.outages.push((start, end));
        self.outages.sort_unstable();
        self.stats.outages += 1;
    }

    /// Whether the link is down at `now`.
    pub fn is_down(&self, now: Tick) -> bool {
        self.outages.iter().any(|(s, e)| now >= *s && now < *e)
    }

    /// Number of messages currently in flight.
    pub fn in_flight(&self) -> usize {
        self.in_flight.len()
    }

    /// Link counters.
    pub fn stats(&self) -> &LinkStats {
        &self.stats
    }

    /// Send a frame at mission time `now`.
    pub fn send(&mut self, now: Tick, frame: &[u8]) -> SendOutcome {
        self.stats.sent += 1;
        self.stats.bytes_sent += frame.len() as u64;

        if self.is_down(now) {
            self.stats.dropped_link_down += 1;
            return SendOutcome::DroppedLinkDown;
        }
        if self.in_flight.len() >= self.config.max_in_flight {
            self.stats.dropped_capacity += 1;
            return SendOutcome::DroppedCapacity;
        }
        if self.rng.chance(self.config.loss_rate) {
            self.stats.lost += 1;
            return SendOutcome::Lost;
        }

        let mut bytes = frame.to_vec();
        if !bytes.is_empty() && self.rng.chance(self.config.corruption_rate) {
            let bit = self.rng.range(0, (bytes.len() * 8) as u64) as usize;
            bytes[bit / 8] ^= 1 << (bit % 8);
            self.stats.corrupted += 1;
        }

        let deliver_at = now + self.sample_delay();
        self.schedule(deliver_at, bytes.clone());
        self.stats.queued += 1;

        if self.rng.chance(self.config.duplicate_rate) {
            let duplicate_at = deliver_at + self.sample_delay();
            self.schedule(duplicate_at, bytes);
            self.stats.duplicated += 1;
        }
        SendOutcome::Queued
    }

    /// Deliver all messages due at or before `now`, in delivery-time order.
    /// `on_frame` receives the delivery time and the frame bytes.
    pub fn deliver_until(&mut self, now: Tick, on_frame: &mut dyn FnMut(Tick, &[u8])) {
        while let Some(&key) = self.in_flight.keys().next() {
            if key.0 > now {
                break;
            }
            let bytes = self.in_flight.remove(&key).expect("key from iterator");
            self.stats.delivered += 1;
            self.stats.bytes_delivered += bytes.len() as u64;
            on_frame(key.0, &bytes);
        }
    }

    /// Next scheduled delivery time, if anything is in flight.
    pub fn next_delivery_time(&self) -> Option<Tick> {
        self.in_flight.keys().next().map(|(t, _)| *t)
    }

    fn sample_delay(&mut self) -> Tick {
        self.config.delay
            + if self.config.jitter > 0 {
                self.rng.range(0, self.config.jitter + 1)
            } else {
                0
            }
    }

    fn schedule(&mut self, at: Tick, bytes: Vec<u8>) {
        self.in_flight.insert((at, self.order), bytes);
        self.order += 1;
        self.stats.max_in_flight = self.stats.max_in_flight.max(self.in_flight.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aphelion_core::time::ms_to_ticks;

    fn collect(link: &mut SimulatedLink, until: Tick) -> Vec<(Tick, Vec<u8>)> {
        let mut out = Vec::new();
        link.deliver_until(until, &mut |t, f| out.push((t, f.to_vec())));
        out
    }

    #[test]
    fn reliable_link_preserves_order_and_delay() {
        let mut link = SimulatedLink::new(LinkConfig::default());
        assert_eq!(link.send(0, b"a"), SendOutcome::Queued);
        assert_eq!(link.send(0, b"b"), SendOutcome::Queued);
        let got = collect(&mut link, ms_to_ticks(10));
        assert_eq!(
            got,
            vec![
                (ms_to_ticks(2), b"a".to_vec()),
                (ms_to_ticks(2), b"b".to_vec())
            ]
        );
        assert_eq!(link.stats().delivered, 2);
        assert_eq!(link.stats().lost, 0);
    }

    #[test]
    fn delivery_is_time_ordered() {
        let mut link = SimulatedLink::new(LinkConfig {
            jitter: ms_to_ticks(5),
            ..LinkConfig::default()
        });
        for i in 0..20 {
            link.send(0, &[i]);
        }
        let got = collect(&mut link, ms_to_ticks(50));
        assert_eq!(got.len(), 20);
        assert!(got.windows(2).all(|w| w[0].0 <= w[1].0));
    }

    #[test]
    fn total_loss_delivers_nothing() {
        let mut link = SimulatedLink::new(LinkConfig {
            loss_rate: 1.0,
            ..LinkConfig::default()
        });
        for _ in 0..10 {
            assert_eq!(link.send(0, b"x"), SendOutcome::Lost);
        }
        assert!(collect(&mut link, ms_to_ticks(100)).is_empty());
        assert_eq!(link.stats().lost, 10);
    }

    #[test]
    fn duplication_and_corruption() {
        let mut link = SimulatedLink::new(LinkConfig {
            duplicate_rate: 1.0,
            corruption_rate: 1.0,
            ..LinkConfig::default()
        });
        link.send(0, b"payload");
        let got = collect(&mut link, ms_to_ticks(100));
        assert_eq!(got.len(), 2, "duplicate expected");
        assert_eq!(link.stats().duplicated, 1);
        assert_eq!(link.stats().corrupted, 1);
        for (_, frame) in &got {
            assert_eq!(frame.len(), b"payload".len());
            let diff_bits: u32 = frame
                .iter()
                .zip(b"payload")
                .map(|(a, b)| (a ^ b).count_ones())
                .sum();
            assert_eq!(diff_bits, 1, "corruption flips exactly one bit");
        }
    }

    #[test]
    fn outage_drops_sends_but_delivers_in_flight() {
        let mut link = SimulatedLink::new(LinkConfig::default());
        link.schedule_outage(ms_to_ticks(1), ms_to_ticks(3));
        link.send(0, b"before");
        assert_eq!(
            link.send(ms_to_ticks(1), b"during1"),
            SendOutcome::DroppedLinkDown
        );
        assert_eq!(
            link.send(ms_to_ticks(2), b"during2"),
            SendOutcome::DroppedLinkDown
        );
        assert_eq!(link.send(ms_to_ticks(3), b"after"), SendOutcome::Queued);
        let got = collect(&mut link, ms_to_ticks(20));
        let payloads: Vec<&[u8]> = got.iter().map(|(_, f)| f.as_slice()).collect();
        assert_eq!(payloads, vec![b"before".as_slice(), b"after".as_slice()]);
        assert_eq!(link.stats().dropped_link_down, 2);
        assert!(!link.is_down(ms_to_ticks(3)));
    }

    #[test]
    fn in_flight_capacity_is_enforced() {
        let mut link = SimulatedLink::new(LinkConfig {
            delay: ms_to_ticks(10),
            max_in_flight: 1,
            ..LinkConfig::default()
        });
        assert_eq!(link.send(0, b"one"), SendOutcome::Queued);
        assert_eq!(link.send(0, b"two"), SendOutcome::DroppedCapacity);
        assert_eq!(link.in_flight(), 1);
        let _ = collect(&mut link, ms_to_ticks(20));
        assert_eq!(link.send(ms_to_ticks(25), b"three"), SendOutcome::Queued);
        assert_eq!(link.stats().dropped_capacity, 1);
    }

    #[test]
    fn same_seed_same_result_different_seed_differs() {
        let run = |seed: u64| {
            let mut link = SimulatedLink::new(LinkConfig {
                loss_rate: 0.3,
                duplicate_rate: 0.2,
                corruption_rate: 0.2,
                seed,
                ..LinkConfig::default()
            });
            for i in 0..100u32 {
                link.send(i as Tick, &i.to_be_bytes());
            }
            let got = collect(&mut link, ms_to_ticks(1000));
            (got, *link.stats())
        };
        let a = run(7);
        let b = run(7);
        let c = run(8);
        assert_eq!(a, b);
        assert_ne!(a.1, c.1);
    }

    #[test]
    fn stats_conserve_sends() {
        let mut link = SimulatedLink::new(LinkConfig {
            loss_rate: 0.25,
            duplicate_rate: 0.25,
            seed: 3,
            ..LinkConfig::default()
        });
        link.schedule_outage(50, 60);
        for i in 0..200u64 {
            link.send(i, b"frame");
        }
        let _ = collect(&mut link, ms_to_ticks(10));
        let s = link.stats();
        assert_eq!(
            s.sent,
            s.queued + s.lost + s.dropped_link_down + s.dropped_capacity
        );
        assert_eq!(s.delivered, s.queued + s.duplicated);
    }
}
