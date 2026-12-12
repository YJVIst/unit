//! Runtime failures are scoped to one child. Authorization, reporting and
//! the durable journal are shared and still fence the entire server.
use super::*;
use astriva_protocol::{EngineReport, EngineState, EngineStatus};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) enum Core {
    SingBox,
    Xray,
}

const CORES: &[Core] = &[Core::SingBox, Core::Xray];

impl Core {
    fn name(self) -> &'static str {
        match self {
            Self::SingBox => "sing-box",
            Self::Xray => "Xray",
        }
    }

    fn handles(self, node: &astriva_protocol::Node) -> bool {
        let selected = if astriva_protocol::xray::enabled(&node.protocol, &node.protocol_options) {
            Self::Xray
        } else {
            Self::SingBox
        };
        self == selected
    }
}

pub(super) enum DeviceSource {
    Http(String),
    Socket(PathBuf),
}
// A slow control socket must not delay admission refresh for another child.
// Record the owning PID even when a task panics or completes after a restart.
#[derive(Default)]
pub(super) struct DeviceJobs {
    tasks: tokio::task::JoinSet<Result<()>>,
    owners: BTreeMap<tokio::task::Id, (Core, u32)>,
}
impl DeviceJobs {
    pub(super) fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }

    pub(super) async fn join_next(&mut self) -> Option<(Core, u32, Result<()>)> {
        let (id, result) = match self.tasks.join_next_with_id().await? {
            Ok(pair) => pair,
            Err(err) => (err.id(), Err(err.into())),
        };
        let (core, pid) = self.owners.remove(&id)?;
        Some((core, pid, result))
    }

    fn start(&mut self, core: Core, pid: u32, source: DeviceSource, transport: channel::Transport) {
        let handle = self.tasks.spawn(xray::devices(source, transport));
        self.owners.insert(handle.id(), (core, pid));
    }
}

#[derive(Default)]
pub(super) struct Supervisor {
    current: EngineReport,
    negotiated: bool,
    retry_at: BTreeMap<Core, Instant>,
}

impl Supervisor {
    pub(super) fn report(&self) -> Option<EngineReport> {
        self.negotiated.then(|| self.current.clone())
    }

    pub(super) fn applied_revision(&self) -> &str {
        if self
            .current
            .states
            .values()
            .any(|s| matches!(s.state, EngineState::Failed | EngineState::Waiting))
        {
            ""
        } else {
            &self.current.revision
        }
    }

    pub(super) fn errors(&self) -> String {
        self.current
            .states
            .iter()
            .filter(|(_, s)| !s.message.is_empty())
            .map(|(name, s)| format!("{name} · {}", s.message))
            .collect::<Vec<_>>()
            .join("；")
    }

    fn record(&mut self, core: Core, state: EngineState, message: String, restart: i64) {
        let name = core.name();
        let previous = self.current.states.get(name);
        if previous.is_none_or(|old| {
            old.state != state || old.message != message || old.restart != restart
        }) {
            eprintln!("core={name} state={state:?} restart={restart} {message}");
        }
        if matches!(state, EngineState::Failed | EngineState::Waiting) {
            self.retry_at
                .insert(core, Instant::now() + Duration::from_secs(5));
        } else {
            self.retry_at.remove(&core);
        }
        self.current.states.insert(
            name.into(),
            EngineStatus {
                state,
                message,
                restart,
            },
        );
    }
}

impl Runtime {
    fn child(&mut self, core: Core) -> &mut Option<Child> {
        match core {
            Core::SingBox => &mut self.child,
            Core::Xray => &mut self.xray.child,
        }
    }

    pub(super) fn pid(&mut self, core: Core) -> Option<u32> {
        self.child(core).as_ref().and_then(Child::id)
    }

    async fn collect_core(&mut self, core: Core) -> Result<()> {
        match core {
            Core::SingBox => self.collect_singbox().await,
            Core::Xray => {
                self.xray
                    .collect(&mut self.pending, &mut self.journal)
                    .await
            }
        }
    }

    async fn stop_core(&mut self, core: Core) {
        if core != Core::SingBox {
            let _ = self.collect_core(core).await;
        }
        match core {
            Core::SingBox => self.stop_singbox().await,
            Core::Xray => self.xray.stop().await,
        }
    }

    pub(super) async fn stop(&mut self) {
        for &core in CORES {
            self.stop_core(core).await;
        }
        self.engines = Supervisor::default();
    }

    pub(super) async fn fail_core(&mut self, core: Core, message: String) {
        let restart = self
            .engines
            .current
            .states
            .get(core.name())
            .map_or(0, |s| s.restart);
        self.stop_core(core).await;
        self.engines
            .record(core, EngineState::Failed, message, restart);
    }

    pub(super) async fn sample(&mut self, jobs: &mut DeviceJobs, transport: &channel::Transport) {
        for &core in CORES {
            let Some(pid) = self.pid(core) else { continue };
            if self.collect_core(core).await.is_err() {
                self.fail_core(core, "进程退出或流量统计不可用，等待重试".into())
                    .await;
                continue;
            }
            if !jobs.owners.values().any(|owner| *owner == (core, pid)) {
                let source = match core {
                    Core::SingBox => DeviceSource::Http(self.clash_secret.clone()),
                    Core::Xray => DeviceSource::Socket(self.xray.control.clone()),
                };
                jobs.start(core, pid, source, transport.clone());
            }
        }
    }

    fn due(&mut self, core: Core, changed: bool) -> bool {
        if changed {
            return true;
        }
        if let Some(at) = self.engines.retry_at.get(&core) {
            return Instant::now() >= *at;
        }
        if let Some(child) = self.child(core) {
            if !matches!(child.try_wait(), Ok(None)) {
                return true;
            }
            return match core {
                Core::SingBox => now() >= self.authorized_until,
                Core::Xray => now() >= self.xray.authorized_until(),
            };
        }
        !self.engines.current.states.contains_key(core.name())
    }

    async fn apply_core(
        &mut self,
        core: Core,
        c: &AgentConfig,
        d: &Desired,
        deadline: Instant,
    ) -> Result<String> {
        let subset = Desired {
            engine_restarts: None,
            doh_server: false,
            revision: d.revision.clone(),
            nodes: d
                .nodes
                .iter()
                .filter(|n| core.handles(n))
                .cloned()
                .collect(),
            lease_seconds: d.lease_seconds,
        };
        match core {
            Core::SingBox => {
                // Shared ACME provider must also renew certificates for sibling cores.
                let mut acme: Vec<_> = d
                    .nodes
                    .iter()
                    .filter(|n| {
                        !core.handles(n)
                            && n.cert_mode == "acme"
                            && n.users.iter().any(|u| u.expires_at > now())
                    })
                    .map(|n| (n.cert_domain.clone(), n.acme_email.clone()))
                    .collect();
                acme.sort();
                acme.dedup();
                self.apply_singbox(c, &subset, deadline, &acme).await?;
                Ok(String::new())
            }
            Core::Xray => {
                self.xray
                    .apply(c, &subset, deadline, &mut self.pending, &mut self.journal)
                    .await?;
                Ok(self.xray.waiting.clone())
            }
        }
    }

    pub(super) async fn apply(&mut self, c: &AgentConfig, d: &Desired, deadline: Instant) {
        let changed = self.engines.current.revision != d.revision;
        self.engines.negotiated = d.engine_restarts.is_some();
        self.engines.current.revision.clone_from(&d.revision);

        for &core in CORES {
            if !self.due(core, changed) {
                continue;
            }
            let restart = d
                .engine_restarts
                .as_ref()
                .and_then(|m| m.get(core.name()))
                .copied()
                .unwrap_or_default();
            if self
                .engines
                .current
                .states
                .get(core.name())
                .is_some_and(|s| s.restart != restart)
            {
                self.stop_core(core).await;
            }
            let result = tokio::time::timeout(
                deadline.saturating_duration_since(Instant::now()),
                self.apply_core(core, c, d, deadline),
            )
            .await;
            let (status, message) = match result {
                Ok(Ok(msg)) if !msg.is_empty() => (EngineState::Waiting, msg),
                Ok(Ok(_)) if self.pid(core).is_some() => (EngineState::Running, String::new()),
                Ok(Ok(_)) => (EngineState::Idle, String::new()),
                Ok(Err(err)) => {
                    self.stop_core(core).await;
                    let reason = err.to_string();
                    // Forward only known local diagnostics, never raw config or process output.
                    let message = if reason.starts_with(core.name())
                        && reason.chars().any(|ch| !ch.is_ascii())
                    {
                        reason.chars().take(128).collect()
                    } else {
                        "配置或启动失败，请检查内核、端口与证书".into()
                    };
                    (EngineState::Failed, message)
                }
                Err(_) => {
                    self.stop().await;
                    return;
                }
            };
            self.engines.record(core, status, message, restart);
        }
    }
}
