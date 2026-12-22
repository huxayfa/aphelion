//! `aphelion-sim` command line entry point.

use aphelion_core::log::Level;
use aphelion_core::queue::OverflowPolicy;
use aphelion_core::time::ms_to_ticks;
use aphelion_kernel::Policy;
use aphelion_sim::config::{ScenarioConfig, default_tasks, overload_tasks};
use aphelion_sim::scenario::RunOptions;
use aphelion_sim::summary;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
aphelion-sim - APHELION spacecraft computing platform simulator

USAGE:
    aphelion-sim [OPTIONS]

OPTIONS:
    --duration-ms <MS>      Simulated mission duration (default 10000)
    --policy <P>            rms | edf | fp (default rms)
    --seed <N>              Random seed (default 42)
    --jitter-pct <N>        Execution-time variability, percent of WCET (0-100)
    --workload <W>          normal | overload (default normal)
    --loss <F>              Frame loss probability 0..1 (default 0.02)
    --duplicate <F>         Frame duplication probability (default 0.01)
    --corrupt <F>           Frame corruption probability (default 0.005)
    --delay-ms <MS>         Base one-way link delay (default 5)
    --link-jitter-ms <MS>   Extra uniform link delay (default 0)
    --outage <A:B|none>     Link outage window in ms, e.g. 4000:6000 (default 4000:6000)
    --queue-cap <N>         Telemetry queue capacity (default 32)
    --queue-policy <P>      reject | drop-oldest (default reject)
    --drain-per-ms <N>      Downlink packets per simulated ms (default 2)
    --checkpoint-period-ms <MS>  Checkpoint interval, 0 disables (default 500)
    --corrupt-checkpoint-at <MS|none>  Corrupt newest checkpoint at this time (default 7000)
    --recover-checkpoint-at <MS|none>  Attempt checkpoint recovery at this time (default 7500)
    --command-at <MS|none>  Uplink a command at this time (default 8250)
    --command-id <N>        Command id: 1 telemetry-period, 2 checkpoint, 3 safe-mode, 4 heartbeat (default 2)
    --command-role <R>      operator | engineer | admin (default engineer)
    --command-tamper        Corrupt the signed command after signing (negative test)
    --dashboard             Serve the ground dashboard (implies --realtime)
    --port <N>              Dashboard port, 0 = ephemeral (default 8080)
    --realtime              Pace the simulation against the wall clock
    --fast                  Do not pace, even with --dashboard
    --json-out <PATH>       Write the full result JSON
    --quiet                 Do not print the human report
    --debug                 Enable debug logging
    -h, --help              Show this help
";

struct Cli {
    config: ScenarioConfig,
    dashboard: bool,
    port: u16,
    realtime: Option<bool>,
    json_out: Option<PathBuf>,
    quiet: bool,
    debug: bool,
}

fn main() -> ExitCode {
    match parse(std::env::args().skip(1)) {
        Ok(cli) => match execute(cli) {
            Ok(()) => ExitCode::SUCCESS,
            Err(msg) => {
                eprintln!("error: {msg}");
                ExitCode::FAILURE
            }
        },
        Err(ParseOutcome::Help) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Err(ParseOutcome::Error(msg)) => {
            eprintln!("error: {msg}");
            eprintln!();
            eprintln!("{USAGE}");
            ExitCode::FAILURE
        }
    }
}

fn execute(cli: Cli) -> Result<(), String> {
    if cli.debug {
        aphelion_core::log::set_level(Level::Debug);
    }
    let realtime = cli.realtime.unwrap_or(cli.dashboard);
    let result = aphelion_sim::run_with(
        cli.config,
        RunOptions {
            dashboard_port: cli.dashboard.then_some(cli.port),
            realtime,
        },
    )
    .map_err(|e| e.to_string())?;

    if !cli.quiet {
        summary::print_report(&result);
    }
    if let Some(path) = cli.json_out {
        let doc = summary::full_json(&result).to_json_string();
        std::fs::write(&path, doc + "\n")
            .map_err(|e| format!("writing {}: {e}", path.display()))?;
        eprintln!("wrote {}", path.display());
    }
    if let Some(url) = &result.dashboard_url {
        eprintln!("dashboard served at {url} during the run");
    }
    Ok(())
}

#[derive(Debug)]
enum ParseOutcome {
    Help,
    Error(String),
}

impl From<String> for ParseOutcome {
    fn from(msg: String) -> Self {
        ParseOutcome::Error(msg)
    }
}

fn parse(args: impl Iterator<Item = String>) -> Result<Cli, ParseOutcome> {
    let mut config = ScenarioConfig::default();
    let mut dashboard = false;
    let mut port = 8080u16;
    let mut realtime: Option<bool> = None;
    let mut json_out = None;
    let mut quiet = false;
    let mut debug = false;

    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        let mut value = || -> Result<String, ParseOutcome> {
            args.next()
                .ok_or_else(|| ParseOutcome::Error(format!("missing value for {arg}")))
        };
        let num = |v: String, what: &str| -> Result<u64, ParseOutcome> {
            v.parse::<u64>()
                .map_err(|_| ParseOutcome::Error(format!("invalid {what}: {v}")))
        };
        let float = |v: String, what: &str| -> Result<f64, ParseOutcome> {
            v.parse::<f64>()
                .map_err(|_| ParseOutcome::Error(format!("invalid {what}: {v}")))
        };
        match arg.as_str() {
            "-h" | "--help" => return Err(ParseOutcome::Help),
            "--duration-ms" => config.duration = ms_to_ticks(num(value()?, "duration")?),
            "--policy" => {
                let v = value()?;
                config.policy = Policy::parse(&v)
                    .ok_or_else(|| ParseOutcome::Error(format!("unknown policy: {v}")))?;
            }
            "--seed" => config.seed = num(value()?, "seed")?,
            "--jitter-pct" => {
                let v = num(value()?, "jitter")?;
                if v > 100 {
                    return Err(ParseOutcome::Error("jitter percent must be <= 100".into()));
                }
                config.jitter_percent = v as u8;
            }
            "--workload" => {
                let v = value()?;
                config.tasks = match v.as_str() {
                    "normal" => default_tasks(),
                    "overload" => overload_tasks(),
                    other => {
                        return Err(ParseOutcome::Error(format!("unknown workload: {other}")));
                    }
                };
            }
            "--loss" => config.loss_rate = float(value()?, "loss rate")?,
            "--duplicate" => config.duplicate_rate = float(value()?, "duplicate rate")?,
            "--corrupt" => config.corruption_rate = float(value()?, "corruption rate")?,
            "--delay-ms" => config.link_delay = ms_to_ticks(num(value()?, "link delay")?),
            "--link-jitter-ms" => config.link_jitter = ms_to_ticks(num(value()?, "link jitter")?),
            "--outage" => {
                let v = value()?;
                config.outage = parse_outage(&v)?;
            }
            "--queue-cap" => config.queue_capacity = num(value()?, "queue capacity")? as usize,
            "--queue-policy" => {
                let v = value()?;
                config.queue_policy = match v.as_str() {
                    "reject" => OverflowPolicy::RejectNewest,
                    "drop-oldest" => OverflowPolicy::DropOldest,
                    other => {
                        return Err(ParseOutcome::Error(format!(
                            "unknown queue policy: {other}"
                        )));
                    }
                };
            }
            "--drain-per-ms" => config.drain_per_ms = num(value()?, "drain rate")? as usize,
            "--checkpoint-period-ms" => {
                config.checkpoint_period = ms_to_ticks(num(value()?, "checkpoint period")?)
            }
            "--corrupt-checkpoint-at" => {
                config.checkpoint_corrupt_at = parse_optional_ms(&value()?)?
            }
            "--recover-checkpoint-at" => {
                config.checkpoint_recover_at = parse_optional_ms(&value()?)?
            }
            "--command-at" => config.command_at = parse_optional_ms(&value()?)?,
            "--command-id" => config.command_id = num(value()?, "command id")? as u16,
            "--command-role" => {
                let v = value()?;
                config.command_role = match v.as_str() {
                    "operator" => 1,
                    "engineer" => 2,
                    "admin" => 3,
                    other => {
                        return Err(ParseOutcome::Error(format!("unknown role: {other}")));
                    }
                };
            }
            "--command-tamper" => config.command_tamper = true,
            "--dashboard" => dashboard = true,
            "--port" => port = num(value()?, "port")? as u16,
            "--realtime" => realtime = Some(true),
            "--fast" => realtime = Some(false),
            "--json-out" => json_out = Some(PathBuf::from(value()?)),
            "--quiet" => quiet = true,
            "--debug" => debug = true,
            other => return Err(ParseOutcome::Error(format!("unknown argument: {other}"))),
        }
    }

    Ok(Cli {
        config,
        dashboard,
        port,
        realtime,
        json_out,
        quiet,
        debug,
    })
}

fn parse_optional_ms(v: &str) -> Result<Option<u64>, ParseOutcome> {
    if v == "none" {
        return Ok(None);
    }
    let ms: u64 = v
        .parse()
        .map_err(|_| ParseOutcome::Error(format!("invalid mission time: {v}")))?;
    Ok(Some(ms_to_ticks(ms)))
}

fn parse_outage(v: &str) -> Result<Option<(u64, u64)>, ParseOutcome> {
    if v == "none" {
        return Ok(None);
    }
    let (a, b) = v
        .split_once(':')
        .ok_or_else(|| ParseOutcome::Error(format!("outage must be START:END or none, got {v}")))?;
    let start: u64 = a
        .parse()
        .map_err(|_| ParseOutcome::Error(format!("invalid outage start: {a}")))?;
    let end: u64 = b
        .parse()
        .map_err(|_| ParseOutcome::Error(format!("invalid outage end: {b}")))?;
    if start >= end {
        return Err(ParseOutcome::Error("outage start must be < end".into()));
    }
    Ok(Some((ms_to_ticks(start), ms_to_ticks(end))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> Result<Cli, ParseOutcome> {
        parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn defaults() {
        let cli = parse_args(&[]).unwrap();
        assert_eq!(cli.config, ScenarioConfig::default());
        assert!(!cli.dashboard);
        assert_eq!(cli.port, 8080);
    }

    #[test]
    fn overrides() {
        let cli = parse_args(&[
            "--duration-ms",
            "500",
            "--policy",
            "edf",
            "--seed",
            "9",
            "--loss",
            "0.5",
            "--outage",
            "100:200",
            "--queue-cap",
            "4",
            "--queue-policy",
            "drop-oldest",
            "--dashboard",
            "--port",
            "0",
            "--fast",
        ])
        .unwrap();
        assert_eq!(cli.config.duration, 500_000);
        assert_eq!(cli.config.policy, Policy::EarliestDeadlineFirst);
        assert_eq!(cli.config.seed, 9);
        assert_eq!(cli.config.loss_rate, 0.5);
        assert_eq!(cli.config.outage, Some((100_000, 200_000)));
        assert_eq!(cli.config.queue_capacity, 4);
        assert_eq!(cli.config.queue_policy, OverflowPolicy::DropOldest);
        assert!(cli.dashboard);
        assert_eq!(cli.port, 0);
        assert_eq!(cli.realtime, Some(false));
    }

    #[test]
    fn rejects_bad_values() {
        assert!(matches!(
            parse_args(&["--policy", "bogus"]),
            Err(ParseOutcome::Error(_))
        ));
        assert!(matches!(
            parse_args(&["--duration-ms"]),
            Err(ParseOutcome::Error(_))
        ));
        assert!(matches!(
            parse_args(&["--outage", "5:5"]),
            Err(ParseOutcome::Error(_))
        ));
        assert!(matches!(
            parse_args(&["--jitter-pct", "101"]),
            Err(ParseOutcome::Error(_))
        ));
        assert!(matches!(
            parse_args(&["--nope"]),
            Err(ParseOutcome::Error(_))
        ));
    }

    #[test]
    fn help_is_special() {
        assert!(matches!(parse_args(&["--help"]), Err(ParseOutcome::Help)));
        assert_eq!(parse_outage("none").unwrap(), None);
    }
}
