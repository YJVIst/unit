//! CPU-sized pools within a database-wide connection budget; explicit settings win.
use anyhow::{Context, Result, ensure};
use sqlx::PgPool;

pub struct Resources {
    pub pools: [u32; 4],
    pub cache_bytes: usize,
    pub config_builds: usize,
    pub telemetry_bytes: usize,
}
const NAMES: [&str; 4] = [
    "ASTRIVA_DB_CONNECTIONS",
    "ASTRIVA_AGENT_DB_CONNECTIONS",
    "ASTRIVA_ADMISSION_DB_CONNECTIONS",
    "ASTRIVA_CONTROL_DB_CONNECTIONS",
];
pub fn password_jobs() -> usize {
    password_budget(
        std::thread::available_parallelism().map_or(1, |n| n.get()),
        effective_memory(),
    )
}
fn password_budget(cpus: usize, memory: u64) -> usize {
    // Argon2's unchanged default needs about 19 MiB; budget 32 MiB per job and
    // at most one eighth of effective memory. High-CPU small containers stay bounded.
    cpus.min((memory / (256 * 1024 * 1024)).max(1) as usize)
        .clamp(1, 32)
}
fn setting(name: &str, maximum: u32) -> Result<Option<u32>> {
    match std::env::var(name) {
        Ok(v) => {
            let n = v
                .parse::<u32>()
                .with_context(|| format!("{name} must be an integer"))?;
            ensure!(
                (1..=maximum).contains(&n),
                "{name} must be between 1 and {maximum}"
            );
            Ok(Some(n))
        }
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(_) => anyhow::bail!("{name} is invalid"),
    }
}
fn allocate(cpus: u32, budget: u32, overrides: [Option<u32>; 4]) -> Result<[u32; 4]> {
    let cpus = cpus.clamp(1, 256);
    let targets = [
        (cpus * 2).min(256),
        (cpus * 4).min(256),
        (cpus * 2).min(256),
        cpus.max(2),
    ];
    let mut pools = overrides.map(|v| v.unwrap_or(2));
    ensure!(
        pools[3] >= 2,
        "ASTRIVA_CONTROL_DB_CONNECTIONS needs at least 2 connections (one is reserved for notifications)"
    );
    ensure!(
        pools.iter().sum::<u32>() <= budget,
        "Database pool settings exceed ASTRIVA_DB_CONNECTION_BUDGET; reduce explicit pool limits or increase the available database budget"
    );
    // Weighted filling preserves isolation even when PostgreSQL limits are below CPU targets.
    while pools.iter().sum::<u32>() < budget {
        let next = (0..4)
            .filter(|&i| overrides[i].is_none() && pools[i] < targets[i])
            .min_by_key(|&i| (u64::from(pools[i]) * 65536 / u64::from(targets[i]), i));
        match next {
            Some(i) => pools[i] += 1,
            None => break,
        }
    }
    Ok(pools)
}
impl Resources {
    pub async fn detect(db: &PgPool) -> Result<Self> {
        let available: i32 = sqlx::query_scalar("SELECT current_setting('max_connections')::int - current_setting('superuser_reserved_connections')::int - COALESCE(current_setting('reserved_connections', true),'0')::int")
            .fetch_one(db).await?;
        ensure!(
            available >= 12,
            "PostgreSQL needs at least 12 non-reserved connections"
        );
        let available = available as u32;
        // Leave at least 25% (and four connections) to maintenance and other clients.
        // Shared PostgreSQL servers/multiple panel processes should set an explicit budget.
        let budget = setting("ASTRIVA_DB_CONNECTION_BUDGET", available - 4)?
            .unwrap_or((available * 3 / 4).min(available - 4));
        let mut overrides = [None; 4];
        for (i, name) in NAMES.iter().enumerate() {
            overrides[i] = setting(name, 256)?;
        }
        let cpus = std::thread::available_parallelism().map_or(1, |n| n.get().min(256) as u32);
        let pools = allocate(cpus, budget, overrides)?;
        let memory = effective_memory();
        let (default_cache, config_builds, telemetry_bytes) =
            memory_budgets(cpus, memory, pools[1]);
        let cache_bytes = match std::env::var("ASTRIVA_CONFIG_CACHE_MIB") {
            Ok(v) => {
                let n: usize = v
                    .parse()
                    .context("ASTRIVA_CONFIG_CACHE_MIB must be an integer")?;
                ensure!(n <= 4096, "ASTRIVA_CONFIG_CACHE_MIB must be 0..4096");
                n * 1024 * 1024
            }
            Err(std::env::VarError::NotPresent) => default_cache,
            Err(e) => return Err(e.into()),
        };
        let config_builds =
            setting("ASTRIVA_CONFIG_BUILD_CONCURRENCY", 64)?.map_or(config_builds, |v| v as usize);
        tracing::info!(
            cpus,
            password_jobs = password_jobs(),
            memory_bytes = memory,
            cache_bytes,
            config_builds,
            telemetry_bytes,
            budget,
            interactive = pools[0],
            telemetry = pools[1],
            admission = pools[2],
            control = pools[3],
            "controller resource budget"
        );
        Ok(Self {
            pools,
            cache_bytes,
            config_builds,
            telemetry_bytes,
        })
    }
}

// Respect a container/systemd memory limit as well as host RAM. Walk ancestors:
// a service can be unlimited itself but constrained by its parent slice.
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
fn memory_budgets(cpus: u32, memory: u64, reporting: u32) -> (usize, usize, usize) {
    let mib = 1024 * 1024;
    let cache = (memory / 64).min(256 * mib) as usize;
    let builds = (cpus as u64).min(memory / (64 * mib)).clamp(1, 32) as usize;
    let telemetry = ((reporting as u64 * mib / 2).clamp(8 * mib, 128 * mib))
        .min((memory / 32).max(mib)) as usize;
    (cache, builds, telemetry)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn password_work_scales_with_both_memory_and_cpu() {
        let mib = 1024 * 1024;
        assert_eq!(password_budget(64, 256 * mib), 1);
        assert_eq!(password_budget(1, 16 * 1024 * mib), 1);
        assert_eq!(password_budget(2, 512 * mib), 2);
        assert_eq!(password_budget(64, 64 * 1024 * mib), 32);
    }
    #[test]
    fn memory_limits_bound_parallel_work_on_high_cpu_hosts() {
        let mib = 1024 * 1024;
        assert_eq!(
            memory_budgets(64, 256 * mib, 256),
            (4 * mib as usize, 4, 8 * mib as usize)
        );
        assert_eq!(
            memory_budgets(64, 64 * 1024 * mib, 256),
            (256 * mib as usize, 32, 128 * mib as usize)
        );
        assert_eq!(
            memory_budgets(2, 512 * mib, 8),
            (8 * mib as usize, 2, 8 * mib as usize)
        );
        assert_eq!(
            memory_budgets(4, 16 * 1024 * mib, 16),
            (256 * mib as usize, 4, 8 * mib as usize)
        );
    }
    #[test]
    fn scales_with_cpu_without_exceeding_database_budget() {
        assert_eq!(allocate(4, 117, [None; 4]).unwrap(), [8, 16, 8, 4]);
        assert_eq!(allocate(16, 300, [None; 4]).unwrap(), [32, 64, 32, 16]);
        for cpu in [1, 2, 4, 8, 16, 64, 256] {
            for budget in [8, 12, 36, 72, 300, 1024] {
                let p = allocate(cpu, budget, [None; 4]).unwrap();
                assert!(p.iter().sum::<u32>() <= budget);
                assert!(p.iter().all(|n| (2..=256).contains(n)));
            }
        }
    }
    #[test]
    fn respects_overrides_and_rejects_impossible_budgets() {
        let p = allocate(32, 40, [Some(3), None, Some(9), None]).unwrap();
        assert_eq!((p[0], p[2], p.iter().sum::<u32>()), (3, 9, 40));
        assert!(allocate(8, 8, [Some(8), None, None, None]).is_err());
        assert!(allocate(8, 100, [None, None, None, Some(1)]).is_err());
    }
}
