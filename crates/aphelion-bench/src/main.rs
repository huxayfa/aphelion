//! `aphelion-bench` - reproducible host-level microbenchmarks.
//!
//! Methodology: each benchmark is warmed up, then executed in batches. Every
//! batch yields one sample of per-operation nanoseconds; the report shows the
//! distribution over samples (nearest-rank percentiles), never just a mean.
//! Results depend on the host and toolchain and are not simulation results.
//!
//! Run: `cargo run --release -p aphelion-bench -- [--quick] [--json-out PATH]`

use aphelion_comms::{FrameDecoder, LinkConfig, SimulatedLink, encode_frame};
use aphelion_core::json::Json;
use aphelion_core::queue::{BoundedQueue, OverflowPolicy};
use aphelion_core::stats::SampleStats;
use aphelion_telemetry::{Packet, SequenceTracker, TaskEventPayload, crc32_ieee};
use std::time::Instant;

struct BenchRow {
    name: &'static str,
    unit: &'static str,
    ops_per_sample: u64,
    stats: SampleStats,
    note: String,
}

struct BenchHarness {
    quick: bool,
    rows: Vec<BenchRow>,
}

impl BenchHarness {
    fn new(quick: bool) -> Self {
        Self {
            quick,
            rows: Vec::new(),
        }
    }

    /// Measure `op` in batches; each batch is one sample.
    fn measure<F: FnMut()>(
        &mut self,
        name: &'static str,
        unit: &'static str,
        batch: u64,
        reps: u64,
        mut op: F,
    ) {
        self.measure_with_note(name, unit, batch, reps, String::new(), &mut op);
    }

    fn measure_with_note<F: FnMut()>(
        &mut self,
        name: &'static str,
        unit: &'static str,
        batch: u64,
        reps: u64,
        note: String,
        op: &mut F,
    ) {
        let reps = if self.quick { reps.max(3) / 3 } else { reps };
        let warmup = batch.min(100);
        for _ in 0..warmup {
            op();
        }
        let mut per_op = Vec::with_capacity(reps as usize);
        for _ in 0..reps {
            let start = Instant::now();
            for _ in 0..batch {
                op();
            }
            let elapsed_ns = start.elapsed().as_nanos() as u64;
            per_op.push((elapsed_ns / batch).max(1));
        }
        self.rows.push(BenchRow {
            name,
            unit,
            ops_per_sample: batch,
            stats: SampleStats::from_samples(&per_op),
            note,
        });
    }

    fn report(&self, json_out: Option<&std::path::Path>) {
        println!(
            "{:<30} {:<10} {:>8} {:>10} {:>10} {:>10} {:>10}  note",
            "benchmark", "unit", "n", "p50", "p95", "p99", "max"
        );
        println!("{}", "-".repeat(118));
        for row in &self.rows {
            println!(
                "{:<30} {:<10} {:>8} {:>10} {:>10} {:>10} {:>10}  {}",
                row.name,
                row.unit,
                row.stats.count,
                row.stats.p50,
                row.stats.p95,
                row.stats.p99,
                row.stats.max,
                row.note
            );
        }
        println!();
        println!(
            "Host: {} {} · {} · release profile recommended",
            std::env::consts::OS,
            std::env::consts::ARCH,
            cpu_model()
        );
        println!(
            "Percentiles are nearest-rank over per-batch samples; results are host-dependent."
        );

        if let Some(path) = json_out {
            let rows: Vec<Json> = self
                .rows
                .iter()
                .map(|r| {
                    Json::object([
                        ("name", Json::from(r.name)),
                        ("unit", Json::from(r.unit)),
                        ("ops_per_sample", Json::from(r.ops_per_sample)),
                        ("samples", Json::from(r.stats.count)),
                        ("p50", Json::from(r.stats.p50)),
                        ("p95", Json::from(r.stats.p95)),
                        ("p99", Json::from(r.stats.p99)),
                        ("max", Json::from(r.stats.max)),
                        ("mean", Json::from(r.stats.mean)),
                        ("note", Json::from(r.note.as_str())),
                    ])
                })
                .collect();
            let doc = Json::object([
                (
                    "host",
                    Json::object([
                        ("os", Json::from(std::env::consts::OS)),
                        ("arch", Json::from(std::env::consts::ARCH)),
                        ("cpu", Json::from(cpu_model())),
                    ]),
                ),
                ("quick", Json::from(self.quick)),
                ("benchmarks", Json::Array(rows)),
            ]);
            if let Err(e) = std::fs::write(path, doc.to_json_string() + "\n") {
                eprintln!("error writing {}: {e}", path.display());
            } else {
                eprintln!("wrote {}", path.display());
            }
        }
    }
}

fn cpu_model() -> String {
    #[cfg(target_os = "linux")]
    {
        if let Ok(text) = std::fs::read_to_string("/proc/cpuinfo") {
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("model name")
                    && let Some(value) = rest.split(':').nth(1)
                {
                    return value.trim().to_string();
                }
            }
        }
    }
    "unknown CPU".to_string()
}

fn main() {
    let mut quick = false;
    let mut json_out = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--quick" => quick = true,
            "--json-out" => {
                json_out = args.next().map(std::path::PathBuf::from);
                if json_out.is_none() {
                    eprintln!("error: --json-out requires a path");
                    std::process::exit(2);
                }
            }
            "-h" | "--help" => {
                println!("usage: aphelion-bench [--quick] [--json-out PATH]");
                return;
            }
            other => {
                eprintln!("error: unknown argument {other}");
                std::process::exit(2);
            }
        }
    }

    let mut h = BenchHarness::new(quick);
    let (batch, reps) = if quick {
        (1_000u64, 9u64)
    } else {
        (10_000, 30)
    };

    // --- packet codec -----------------------------------------------------
    let event = TaskEventPayload {
        task_id: 1,
        job_sequence: 2,
        response_us: 3_000,
        exec_us: 2_500,
        flags: 0,
    };
    let packet = Packet::new(0x0101, 7, 1_000_000, &event).expect("valid packet");
    h.measure("packet_encode", "ns/op", batch, reps, || {
        let p = Packet::new(0x0101, 7, 1_000_000, &event).expect("valid");
        std::hint::black_box(p.encode().expect("encode"));
    });
    let bytes = packet.encode().expect("encode");
    h.measure("packet_decode", "ns/op", batch, reps, || {
        std::hint::black_box(Packet::decode(std::hint::black_box(&bytes)).expect("decode"));
    });

    // --- CRC --------------------------------------------------------------
    let buffer = vec![0x5Au8; 1024];
    h.measure("crc32_1kib", "ns/op", batch, reps, || {
        std::hint::black_box(crc32_ieee(std::hint::black_box(&buffer)));
    });
    if let Some(row) = h.rows.last_mut() {
        let ns = row.stats.p50.max(1) as f64;
        row.note = format!("~{:.0} MB/s at p50", 1e9 / (ns * 1024.0));
    }

    // --- bounded queue ----------------------------------------------------
    let mut queue: BoundedQueue<u64> = BoundedQueue::new(64, OverflowPolicy::RejectNewest);
    h.measure("queue_push_pop", "ns/pair", batch, reps, || {
        queue.push(1);
        std::hint::black_box(queue.pop());
    });

    // --- sequence tracker -------------------------------------------------
    let mut tracker = SequenceTracker::new(64);
    let mut seq = 0u32;
    h.measure("sequence_observe", "ns/op", batch, reps, || {
        seq = seq.wrapping_add(1);
        std::hint::black_box(tracker.observe(seq));
    });

    // --- frame encode / decode -------------------------------------------
    let frame = encode_frame(&bytes);
    h.measure("frame_encode_64b", "ns/op", batch, reps, || {
        std::hint::black_box(encode_frame(std::hint::black_box(&bytes)));
    });
    let mut decoder = FrameDecoder::new(4096);
    h.measure("frame_decode_64b", "ns/op", batch, reps, || {
        decoder.feed(std::hint::black_box(&frame), &mut |_payload| {});
    });

    // --- link send + deliver ---------------------------------------------
    let mut link = SimulatedLink::new(LinkConfig {
        loss_rate: 0.05,
        duplicate_rate: 0.01,
        corruption_rate: 0.01,
        ..LinkConfig::default()
    });
    let mut now = 0u64;
    h.measure("link_send_deliver", "ns/msg", batch, reps, || {
        now += 1_000;
        link.send(now, &frame);
        link.deliver_until(now + 10_000, &mut |_, _| {});
    });

    // --- kernel advance ---------------------------------------------------
    let tasks = aphelion_sim_tasks();
    let mut kernel = aphelion_kernel::Kernel::new(
        tasks,
        aphelion_kernel::KernelConfig {
            policy: aphelion_kernel::Policy::RateMonotonic,
            jitter_percent: 10,
            seed: 3,
            trace_capacity: 1024,
        },
    )
    .expect("valid tasks");
    let mut t = 0u64;
    h.measure("kernel_advance_1ms", "ns/step", batch, reps, || {
        t += 1_000;
        kernel.advance_to(t, &mut |_| {});
    });

    h.report(json_out.as_deref());
}

fn aphelion_sim_tasks() -> Vec<aphelion_kernel::TaskSpec> {
    vec![
        aphelion_kernel::TaskSpec::periodic(1, "adcs", 20, 20, 3, 3),
        aphelion_kernel::TaskSpec::periodic(2, "beacon", 50, 50, 2, 2),
        aphelion_kernel::TaskSpec::periodic(3, "hk", 100, 100, 5, 1),
        aphelion_kernel::TaskSpec::periodic(4, "image", 200, 200, 40, 0),
    ]
}
