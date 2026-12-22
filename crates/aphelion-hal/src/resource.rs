//! Resource monitoring.

/// A point-in-time resource snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResourceSnapshot {
    /// Resident set size in bytes, when the host exposes it.
    pub resident_bytes: Option<u64>,
    /// Process CPU time in microseconds, when the host exposes it.
    pub cpu_time_us: Option<u64>,
}

/// Source of resource usage information.
pub trait ResourceMonitor: Send + Sync {
    fn snapshot(&self) -> ResourceSnapshot;
}

/// Host resource monitor.
///
/// On Linux, reads `VmRSS` from `/proc/self/status`. CPU time is not exposed
/// here because the standard library has no portable CPU-time source; callers
/// that need it must introduce a platform layer deliberately (documented
/// limitation).
#[derive(Debug, Default)]
pub struct HostResourceMonitor;

impl HostResourceMonitor {
    pub fn new() -> Self {
        Self
    }

    #[cfg(target_os = "linux")]
    fn resident_bytes() -> Option<u64> {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
                return Some(kb * 1024);
            }
        }
        None
    }

    #[cfg(not(target_os = "linux"))]
    fn resident_bytes() -> Option<u64> {
        None
    }
}

impl ResourceMonitor for HostResourceMonitor {
    fn snapshot(&self) -> ResourceSnapshot {
        ResourceSnapshot {
            resident_bytes: Self::resident_bytes(),
            cpu_time_us: None,
        }
    }
}

/// A monitor that always returns a fixed snapshot; for deterministic tests.
#[derive(Clone, Copy, Debug)]
pub struct FixedResourceMonitor {
    snapshot: ResourceSnapshot,
}

impl FixedResourceMonitor {
    pub fn new(snapshot: ResourceSnapshot) -> Self {
        Self { snapshot }
    }
}

impl ResourceMonitor for FixedResourceMonitor {
    fn snapshot(&self) -> ResourceSnapshot {
        self.snapshot
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_monitor_returns_configured_snapshot() {
        let snap = ResourceSnapshot {
            resident_bytes: Some(1234),
            cpu_time_us: Some(56),
        };
        let mon = FixedResourceMonitor::new(snap);
        assert_eq!(mon.snapshot(), snap);
    }

    #[test]
    fn host_monitor_does_not_panic() {
        let snap = HostResourceMonitor::new().snapshot();
        if let Some(rss) = snap.resident_bytes {
            assert!(rss > 0);
        }
    }
}
