//! Conservative per-machine budgets; proxy core and OS keep most of the RAM.
use anyhow::{Context, Result, ensure};
use std::time::Duration;

pub struct Budget {
    pub cpus: usize,
    pub memory: u64,
    pub workers: usize,
    pub entries: usize,
    pub batch: usize,
}
impl Budget {
    pub fn from_machine(cpus: usize, memory: u64) -> Self {
        let bytes = (memory / 64).clamp(256 * 1024, 256 * 1024 * 1024);
        // Account for working, durable and in-flight snapshots, serialization,
        // index and ACK metadata, not just the wire representation.
        let entries = (bytes / 1024) as usize;
        Self {
            cpus,
            memory,
            workers: cpus
                .min((memory / (64 * 1024 * 1024)).max(1) as usize)
                .clamp(1, 32),
            entries,
            batch: (cpus * 1000).clamp(1000, 2000).min(entries),
        }
    }
    pub fn detect() -> Result<Self> {
        let cpus = std::thread::available_parallelism().map_or(1, |v| v.get());
        let mut b = Self::from_machine(cpus, effective_memory());
        if let Ok(v) = std::env::var("ASTRIVA_AGENT_QUEUE_ENTRIES") {
            b.entries = v
                .parse()
                .context("ASTRIVA_AGENT_QUEUE_ENTRIES must be an integer")?;
            ensure!(
                (256..=262144).contains(&b.entries),
                "ASTRIVA_AGENT_QUEUE_ENTRIES must be 256..262144"
            );
        }
        if let Ok(v) = std::env::var("ASTRIVA_AGENT_BATCH_ENTRIES") {
            b.batch = v
                .parse()
                .context("ASTRIVA_AGENT_BATCH_ENTRIES must be an integer")?;
            ensure!(
                (1..=2000).contains(&b.batch),
                "ASTRIVA_AGENT_BATCH_ENTRIES must be 1..2000"
            );
        }
        b.batch = b.batch.min(b.entries);
        Ok(b)
    }
}
// Same cgroup ancestor handling as the controller, with no database dependency.
fn effective_memory() -> u64 {
    let physical = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                line.strip_prefix("MemTotal:")
                    .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
                    .and_then(|v| v.checked_mul(1024))
            })
        })
        .unwrap_or(256 * 1024 * 1024);
    let mut limits = vec![physical];
    if let Ok(groups) = std::fs::read_to_string("/proc/self/cgroup") {
        for line in groups.lines() {
            let fields: Vec<_> = line.splitn(3, ':').collect();
            if fields.len() != 3 {
                continue;
            }
            let (base, files): (&str, &[&str]) = if fields[0] == "0" && fields[1].is_empty() {
                ("/sys/fs/cgroup", &["memory.max", "memory.high"])
            } else if fields[1].split(',').any(|v| v == "memory") {
                ("/sys/fs/cgroup/memory", &["memory.limit_in_bytes"])
            } else {
                continue;
            };
            let base = std::path::Path::new(base);
            // Ignore namespace paths containing parent components; root limits remain visible.
            let relative = std::path::Path::new(fields[2].trim_start_matches('/'));
            let mut dir = if relative
                .components()
                .any(|p| p == std::path::Component::ParentDir)
            {
                base.to_path_buf()
            } else {
                base.join(relative)
            };
            loop {
                for file in files {
                    if let Ok(value) = std::fs::read_to_string(dir.join(file))
                        && let Ok(n) = value.trim().parse::<u64>()
                    {
                        limits.push(n);
                    }
                }
                if dir == base || !dir.pop() || !dir.starts_with(base) {
                    break;
                }
            }
        }
    }
    *limits.iter().min().unwrap()
}

/// Feedback concerns telemetry only. Never stretch authorization, sampling or
/// device-monitor deadlines to make a benchmark appear faster.
pub struct Pacing {
    pub batch: usize,
    maximum: usize,
    pub delay: Duration,
    healthy: u8,
}
impl Pacing {
    pub fn new(maximum: usize) -> Self {
        Self {
            batch: maximum,
            maximum,
            delay: Duration::from_millis(2100),
            healthy: 0,
        }
    }
    pub fn observe(&mut self, accepted: bool, elapsed: Duration, pressure: bool) {
        if !accepted || elapsed > Duration::from_secs(2) || pressure {
            self.batch = (self.batch / 2).max(self.maximum.min(100));
            self.delay = (self.delay * 2).min(Duration::from_secs(6));
            self.healthy = 0;
        } else {
            self.healthy += 1;
            if self.healthy >= 4 {
                self.batch = (self.batch + (self.maximum / 8).max(1)).min(self.maximum);
                self.delay = (self.delay / 2).max(Duration::from_millis(2100));
                self.healthy = 0;
            }
        }
    }
}
pub fn pressure() -> bool {
    // PSI is a stall signal, unlike loadavg which also counts unrelated disk waits.
    // Missing PSI on older kernels keeps the bounded latency feedback active.
    ["cpu", "memory", "io"].iter().any(|resource| {
        std::fs::read_to_string(format!("/proc/pressure/{resource}"))
            .ok()
            .is_some_and(|v| {
                v.lines()
                    .next()
                    .and_then(|line| {
                        line.split_whitespace()
                            .find_map(|part| part.strip_prefix("avg10=")?.parse::<f64>().ok())
                    })
                    .is_some_and(|v| v >= 20.0)
            })
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resource_bounds_and_feedback() {
        let small = Budget::from_machine(1, 128 * 1024 * 1024);
        let large = Budget::from_machine(32, 32 * 1024 * 1024 * 1024);
        assert_eq!((small.entries, small.batch), (2048, 1000));
        assert_eq!((large.entries, large.batch), (262144, 2000));
        let mut p = Pacing::new(2000);
        for _ in 0..100 {
            p.observe(false, Duration::from_secs(8), true);
        }
        assert_eq!(p.batch, 100);
        assert_eq!(p.delay, Duration::from_secs(6));
        for _ in 0..100 {
            p.observe(true, Duration::from_millis(20), false);
        }
        assert_eq!(p.batch, 2000);
        assert_eq!(p.delay, Duration::from_millis(2100));
    }
}
