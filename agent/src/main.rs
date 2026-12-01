#![forbid(unsafe_code)]
mod admission;
mod auth_retry;
mod channel;
mod installation;
mod inventory;
mod journal;
mod meter;
mod operations;
mod nodes;
mod resources;
mod xray;
use anyhow::{Context, Result, ensure};
use astriva_protocol::{AgentConfig, Desired, Heartbeat, Usage};
use clap::{CommandFactory, Parser};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::Write,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::process::{Child, Command};
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    operation: Option<operations::Operation>,
    #[arg(long, default_value = "/etc/astriva-agent/config.json")]
    config: PathBuf,
}
#[derive(Clone, PartialEq, prost::Message)]
struct Query {
    #[prost(string, tag = "1")]
    pattern: String,
    #[prost(bool, tag = "2")]
    reset: bool,
    #[prost(string, repeated, tag = "3")]
    patterns: Vec<String>,
    #[prost(bool, tag = "4")]
    regexp: bool,
}
#[derive(Clone, PartialEq, prost::Message)]
struct Stat {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(int64, tag = "2")]
    value: i64,
}
#[derive(Clone, PartialEq, prost::Message)]
struct Stats {
    #[prost(message, repeated, tag = "1")]
    stat: Vec<Stat>,
}
fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let next = path.with_extension("next");
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&next)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    std::fs::rename(next, path)?;
    std::fs::File::open(path.parent().unwrap())?.sync_all()?;
    Ok(())
}
fn private_dir(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
fn load_pending(data: &Path) -> Result<Vec<Usage>> {
    match std::fs::read(data.join("usage.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).context(
            "流量日志损坏，节点停止启动；原 usage.json 已保留，请备份并恢复计量记录后重启，禁止直接清空日志",
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e.into()),
    }
}

#[derive(Default)]
struct ReportingHealth {
    confirmed_batches: u32,
    failed_batches: u32,
    accepted: Option<Instant>,
    blocked: bool,
    error: String,
}
fn heartbeat_error(runtime: &str, reporting: &str) -> String {
    let mut value = format!(
        "{runtime}{}{reporting}",
        if runtime.is_empty() || reporting.is_empty() {
            ""
        } else {
            "；"
        }
    );
    // The controller limit counts UTF-8 bytes, not characters.
    let mut end = value.len().min(2000);
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    value.truncate(end);
    value
}
impl ReportingHealth {
    fn success(&mut self) {
        self.accepted = Some(Instant::now());
        self.blocked = false;
        self.error.clear();
    }
    fn failure(&mut self, status: Option<reqwest::StatusCode>) {
        // Rejected credentials/usage must stop immediately. Transient failures
        // get a bounded retry window independent of configuration polling.
        self.blocked |= status.is_some_and(|s| s.is_client_error() && s.as_u16() != 429);
        self.error = match status {
            Some(s) => format!("流量上报失败（HTTP {}），待确认计量已保留", s.as_u16()),
            None => "流量上报连接失败，待确认计量已保留".into(),
        };
    }
    fn permits_running(&self) -> bool {
        !self.blocked
            && self
                .accepted
                .is_some_and(|t| t.elapsed() <= Duration::from_secs(60))
    }
}
type Counters = BTreeMap<(i64, i64, i32), (i64, i64)>;
// Keep unchanged acknowledged counters out of the journal. The cache is deliberately
// not persisted: replay after a process restart is safe because the controller dedupes.
fn merge_counters(
    pending: &mut Vec<Usage>,
    acknowledged: &HashMap<(i64, i64), (i64, i64)>,
    run: &str,
    counters: impl IntoIterator<Item = ((i64, i64, i32), (i64, i64))>,
) -> bool {
    let indices: HashMap<_, _> = pending
        .iter()
        .enumerate()
        .filter(|(_, u)| u.run_id == run)
        .map(|(i, u)| ((u.grant_id, u.node_id), i))
        .collect();
    let mut changed = false;
    for ((grant_id, node_id, multiplier_bps), (upload, download)) in counters {
        if let Some(&i) = indices.get(&(grant_id, node_id)) {
            let old = &mut pending[i];
            let next = (old.upload.max(upload), old.download.max(download));
            changed |= next != (old.upload, old.download);
            (old.upload, old.download) = next;
        } else if (upload > 0 || download > 0)
            && !acknowledged
                .get(&(grant_id, node_id))
                .is_some_and(|&(up, down)| upload <= up && download <= down)
        {
            pending.push(Usage {
                run_id: run.to_owned(),
                grant_id,
                node_id,
                multiplier_bps,
                upload,
                download,
            });
            changed = true;
        }
    }
    changed
}
fn acknowledge(
    pending: &mut Vec<Usage>,
    acknowledged: &mut HashMap<(i64, i64), (i64, i64)>,
    run: &str,
    batch: &[Usage],
) {
    let confirmed: HashSet<_> = batch
        .iter()
        .map(|u| {
            (
                u.run_id.as_str(),
                u.grant_id,
                u.node_id,
                u.upload,
                u.download,
            )
        })
        .collect();
    pending.retain(|u| {
        !confirmed.contains(&(
            u.run_id.as_str(),
            u.grant_id,
            u.node_id,
            u.upload,
            u.download,
        ))
    });
    for u in batch.iter().filter(|u| u.run_id == run) {
        let old = acknowledged.entry((u.grant_id, u.node_id)).or_default();
        old.0 = old.0.max(u.upload);
        old.1 = old.1.max(u.download);
    }
}
struct Runtime {
    xray: xray::Runtime,
    applied_revision: String,
    protocols_supported: bool,
    authorized_until: i64,
    shadowsocks_supported: bool,
    child: Option<Child>,
    run_id: String,
    hash: String,
    revision: String,
    pending: Vec<Usage>,
    meter: meter::Meter,
    data: PathBuf,
    stats_port: u16,
    clash_secret: String,
    journal: journal::Journal,
    stats_channel: tonic::transport::Channel,
    stats_limit: usize,
}
fn configuration_hash(nodes: &mut [astriva_protocol::Node]) -> Result<String> {
    // Labels are UI data; expiry is enforced by the runtime deadline and user
    // membership. Neither changes the core config for an otherwise identical
    // authorized user. Save/restore only this small metadata, not another JSON tree.
    let metadata: Vec<_> = nodes
        .iter_mut()
        .map(|n| {
            (
                std::mem::take(&mut n.name),
                std::mem::take(&mut n.rate_schedule),
                n.users
                    .iter_mut()
                    .map(|u| std::mem::replace(&mut u.expires_at, 0))
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    let encoded = serde_json::to_vec(&nodes);
    for (node, (name, schedule, expiries)) in nodes.iter_mut().zip(metadata) {
        node.name = name;
        node.rate_schedule = schedule;
        for (user, expires) in node.users.iter_mut().zip(expiries) {
            user.expires_at = expires;
        }
    }
    Ok(hex::encode(Sha256::digest(encoded?)))
}
impl Runtime {
    async fn collect(&mut self) -> Result<()> {
        let xr = self
            .xray
            .collect(&mut self.pending, &mut self.journal)
            .await;
        let sb = self.collect_singbox().await;
        xr.and(sb)
    }
    async fn collect_singbox(&mut self) -> Result<()> {
        if self.child.is_none() {
            return Ok(());
        }
        let mut grpc = tonic::client::Grpc::new(self.stats_channel.clone())
            .max_decoding_message_size(self.stats_limit);
        grpc.ready().await?;
        let response: tonic::Response<Stats> = grpc
            .unary(
                tonic::Request::new(Query {
                    pattern: String::new(),
                    reset: false,
                    patterns: vec!["user>>>".into()],
                    regexp: false,
                }),
                tonic::codegen::http::uri::PathAndQuery::from_static(
                    "/v2ray.core.app.stats.command.StatsService/QueryStats",
                ),
                tonic::codec::ProstCodec::default(),
            )
            .await?;
        let mut counters = BTreeMap::<(i64, i64, i32), (i64, i64)>::new();
        for stat in response.into_inner().stat {
            let fields = stat.name.split(">>>").collect::<Vec<_>>();
            if fields.len() != 4 || fields[0] != "user" || fields[2] != "traffic" {
                continue;
            }
            let Some(id) = stats_identity(fields[1]) else {
                continue;
            };
            let pair = counters.entry(id).or_default();
            match fields[3] {
                "uplink" => pair.0 = stat.value.max(0),
                "downlink" => pair.1 = stat.value.max(0),
                _ => {}
            }
        }
        if self
            .meter
            .observe(&mut self.pending, &self.run_id, counters, now())
        {
            self.journal.dirty(true);
        }
        Ok(())
    }
    async fn stop(&mut self) {
        let _ = self
            .xray
            .collect(&mut self.pending, &mut self.journal)
            .await;
        self.xray.stop().await;
        self.stop_singbox().await;
        self.applied_revision.clear();
    }
    async fn stop_singbox(&mut self) {
        let _ = self.collect_singbox().await;
        if let Some(mut c) = self.child.take() {
            let _ = c.kill().await;
            let _ = c.wait().await;
        }
        self.hash.clear();
        self.revision.clear();
        self.authorized_until = 0;
    }
    async fn apply(&mut self, c: &AgentConfig, d: &Desired, deadline: Instant) -> Result<()> {
        let alive = self
            .child
            .as_mut()
            .is_none_or(|c| c.try_wait().is_ok_and(|v| v.is_none()))
            && self
                .xray
                .child
                .as_mut()
                .is_none_or(|c| c.try_wait().is_ok_and(|v| v.is_none()));
        let expiry = if self.child.is_some() {
            self.authorized_until
        } else {
            i64::MAX
        };
        if alive
            && self.applied_revision == d.revision
            && now() < expiry.min(self.xray.authorized_until())
        {
            return Ok(());
        }
        let mut sb = Desired {
            doh_server:false,
            lease_seconds: d.lease_seconds,
            revision: d.revision.clone(),
            nodes: vec![],
        };
        let mut xr = Desired {
            doh_server:false,
            lease_seconds: d.lease_seconds,
            revision: d.revision.clone(),
            nodes: vec![],
        };
        for n in &d.nodes {
            if astriva_protocol::xray::enabled(&n.protocol, &n.protocol_options) {
                xr.nodes.push(n.clone());
            } else {
                sb.nodes.push(n.clone());
            }
        }
        // The existing certificate provider owns challenge/renewal for both cores.
        let mut acme: Vec<(String, String)> = xr
            .nodes
            .iter()
            .filter(|n| n.cert_mode == "acme" && n.users.iter().any(|u| u.expires_at > now()))
            .map(|n| (n.cert_domain.clone(), n.acme_email.clone()))
            .collect();
        acme.sort();
        acme.dedup();
        self.apply_singbox(c, &sb, deadline, &acme).await?;
        self.xray
            .apply(c, &xr, deadline, &mut self.pending, &mut self.journal)
            .await?;
        self.applied_revision = if self.xray.waiting.is_empty() {
            d.revision.clone()
        } else {
            String::new()
        };
        Ok(())
    }
    async fn apply_singbox(
        &mut self,
        c: &AgentConfig,
        d: &Desired,
        deadline: Instant,
        acme: &[(String, String)],
    ) -> Result<()> {
        ensure!(
            self.protocols_supported
                || d.nodes
                    .iter()
                    .all(|n| matches!(n.protocol.as_str(), "anytls" | "shadowsocks")),
            "New protocols require Astriva core revision 5 or later"
        );
        ensure!(
            self.shadowsocks_supported || d.nodes.iter().all(|n| n.protocol != "shadowsocks"),
            "Shadowsocks requires the matching Astriva core revision 2 or later; reinstall the agent/core bundle"
        );
        if let Some(child) = &mut self.child
            && child.try_wait()?.is_some()
        {
            self.child = None;
            self.hash.clear();
        }
        let checked_at = now();
        // Revision is the controller's digest of the complete desired state.
        // Never skip the process check or cross the earliest retained expiry.
        if self.child.is_some() && d.revision == self.revision && checked_at < self.authorized_until
        {
            return Ok(());
        }
        self.collect_singbox().await?;
        self.meter.configure(&d.nodes)?;
        let mut nodes = d.nodes.clone();
        for n in &mut nodes {
            n.users.retain(|u| u.expires_at > checked_at);
        }
        let authorized_until = nodes
            .iter()
            .flat_map(|n| &n.users)
            .map(|u| u.expires_at)
            .min()
            .unwrap_or(i64::MAX);
        let base_hash = configuration_hash(&mut nodes)?;
        let hash = hex::encode(Sha256::digest(serde_json::to_vec(&(base_hash, acme))?));
        if self.child.is_some() && hash == self.hash {
            self.revision = d.revision.clone();
            self.authorized_until = authorized_until;
            return Ok(());
        }
        if nodes.is_empty() && acme.is_empty() {
            self.stop_singbox().await;
            self.revision = d.revision.clone();
            return Ok(());
        }
        let generation = self.data.join("generations").join(&hash);
        private_dir(&generation)?;
        let mut inbounds = vec![];
        let mut names = HashSet::new();
        let mut domains = acme
            .iter()
            .map(|(domain, _)| domain.clone())
            .collect::<Vec<_>>();
        let mut email = acme
            .first()
            .map(|(_, email)| email.clone())
            .unwrap_or_default();
        for n in &nodes {
            ensure!(
                n.id > 0 && n.port > 0 && n.port != self.stats_port,
                "invalid node port or id"
            );
            for u in &n.users {
                names.insert(astriva_protocol::nodes::identity(
                    u.grant_id,
                    n.id,
                    n.multiplier_bps,
                ));
            }
            if astriva_protocol::nodes::supported(&n.protocol) {
                inbounds.extend(nodes::inbounds(n, &generation, &mut domains, &mut email)?);
                continue;
            }
            let users = n.users.iter().map(|u| {
                json!({"name":astriva_protocol::nodes::identity(u.grant_id,n.id,n.multiplier_bps),"password":u.password})
            }).collect::<Vec<_>>();
            let mut inbound = match n.protocol.as_str() {
                "shadowsocks" => {
                    ensure!(
                        [
                            "2022-blake3-aes-128-gcm",
                            "2022-blake3-aes-256-gcm",
                            "2022-blake3-chacha20-poly1305"
                        ]
                        .contains(&n.ss_method.as_str()),
                        "invalid Shadowsocks method"
                    );
                    ensure!(
                        ["none", "http"].contains(&n.ss_obfs.as_str()),
                        "invalid Shadowsocks obfuscation"
                    );
                    let mut v = json!({"type":"shadowsocks","tag":format!("node-{}",n.id),"listen":"::","listen_port":n.port,"network":"tcp","method":n.ss_method,"password":n.ss_server_key,"users":users,"managed":n.users.is_empty()});
                    if n.ss_obfs == "http" {
                        ensure!(!n.ss_host.is_empty(), "missing HTTP Host");
                        v["yjunit_obfs_host"] = json!(n.ss_host);
                    }
                    v
                }
                "anytls" => {
                    let tls = if n.cert_mode == "acme" {
                        domains.push(n.cert_domain.clone());
                        if email.is_empty() {
                            email = n.acme_email.clone()
                        }
                        json!({"enabled":true,"server_name":n.server_name,"certificate_provider":"managed-acme"})
                    } else {
                        let cert = generation.join(format!("{}.crt", n.id));
                        let key = generation.join(format!("{}.key", n.id));
                        atomic(&cert, n.certificate.as_bytes())?;
                        atomic(&key, n.private_key.as_bytes())?;
                        json!({"enabled":true,"server_name":n.server_name,"certificate_path":cert,"key_path":key})
                    };
                    json!({"type":"anytls","tag":format!("node-{}",n.id),"listen":"::","listen_port":n.port,"users":users,"tls":tls})
                }
                _ => anyhow::bail!("unsupported node protocol"),
            };
            if n.protocol == "anytls" && !n.padding.is_empty() {
                inbound["padding_scheme"] = json!(n.padding);
            }
            inbounds.push(inbound);
        }
        domains.sort();
        domains.dedup();
        let mut names = names.into_iter().collect::<Vec<_>>();
        names.sort();
        let mut config = json!({"log":{"level":"warn","timestamp":true},"dns":{"servers":[{"type":"local","tag":"system"}]},"inbounds":inbounds,"outbounds":[{"type":"direct","tag":"direct"}],"route":{"final":"direct","default_domain_resolver":"system","rules":[{"ip_is_private":true,"action":"reject"}]},"experimental":{"v2ray_api":{"listen":format!("127.0.0.1:{}",self.stats_port),"stats":{"enabled":true,"users":names}}}});
        let mut rules = vec![json!({"ip_is_private":true,"action":"reject"})];
        let mut payload = serde_json::Map::new();
        for n in &nodes {
            let mut patterns = Vec::<String>::new();
            for rule in &n.rules {
                let kind = rule["kind"].as_str().context("invalid audit rule")?;
                ensure!(
                    [
                        "domain",
                        "domain_suffix",
                        "domain_regex",
                        "payload_regex",
                        "port"
                    ]
                    .contains(&kind),
                    "invalid audit rule"
                );
                if kind == "payload_regex" {
                    for v in rule["values"].as_array().context("invalid regex list")? {
                        patterns.push(v.as_str().context("invalid regex")?.to_string());
                    }
                    continue;
                }
                let values = if kind == "port" {
                    json!(
                        rule["values"]
                            .as_array()
                            .context("invalid ports")?
                            .iter()
                            .map(|v| v
                                .as_str()
                                .and_then(|v| v.parse::<u16>().ok())
                                .context("invalid port"))
                            .collect::<Result<Vec<_>>>()?
                    )
                } else {
                    rule["values"].clone()
                };
                let mut r = json!({"inbound":[format!("node-{}",n.id)],"action":"reject"});
                r[kind] = values;
                rules.push(r);
            }
            ensure!(patterns.len() <= 64, "单节点内容正则超过 64 条");
            if !patterns.is_empty() {
                payload.insert(n.id.to_string(), json!(patterns));
            }
        }
        let audit_file = generation.join("audit.json");
        atomic(&audit_file, &serde_json::to_vec(&payload)?)?;
        config["route"]["rules"] = json!(rules);
        config["experimental"]["clash_api"] =
            json!({"external_controller":"127.0.0.1:19092","secret":self.clash_secret});
        if !domains.is_empty() {
            config["certificate_providers"] = json!([{"type":"acme","tag":"managed-acme","domain":domains,"data_directory":self.data.join("acme"),"email":email,"disable_tls_alpn_challenge":true}]);
        }
        let candidate = generation.join("config.json");
        atomic(&candidate, &serde_json::to_vec_pretty(&config)?)?;
        let checked = tokio::time::timeout(
            Duration::from_secs(10),
            Command::new(&c.core_path)
                .env("YJUNIT_AUDIT_FILE", &audit_file)
                .args(["check", "-c"])
                .arg(&candidate)
                .kill_on_drop(true)
                .output(),
        )
        .await?;
        ensure!(
            checked?.status.success(),
            "sing-box 配置校验失败，请检查协议、端口和节点参数"
        );
        self.stop_singbox().await;
        ensure!(
            Instant::now() < deadline
                && nodes
                    .iter()
                    .all(|n| n.users.iter().all(|u| u.expires_at > now())),
            "配置检查期间授权已过期，等待重新核验"
        );
        self.run_id = uuid::Uuid::new_v4().to_string();
        self.meter.reset();
        let child = Command::new(&c.core_path)
            .env(
                "YJUNIT_ADMISSION_URL",
                format!(
                    "{}/api/agent/device-admit",
                    c.controller.trim_end_matches('/')
                ),
            )
            .env("YJUNIT_ADMISSION_SOCKET", self.data.join("admission.sock"))
            .env("YJUNIT_AGENT_TOKEN", &c.token)
            .env("YJUNIT_AUDIT_FILE", &audit_file)
            .args(["run", "-c"])
            .arg(&candidate)
            .current_dir(&self.data)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .kill_on_drop(true)
            .spawn()?;
        self.child = Some(child);
        tokio::time::sleep(Duration::from_millis(400)).await;
        ensure!(
            self.child.as_mut().unwrap().try_wait()?.is_none(),
            "sing-box 启动失败，请检查端口占用与证书验证条件"
        );
        self.hash = hash.clone();
        self.revision = d.revision.clone();
        self.authorized_until = authorized_until;
        // Config generations contain secrets. Retain only the generation used by this core.
        if let Ok(dirs) = std::fs::read_dir(self.data.join("generations")) {
            for item in dirs.flatten() {
                if item.file_name() != std::ffi::OsStr::new(&hash)
                    && item.file_type().is_ok_and(|t| t.is_dir())
                {
                    let _ = std::fs::remove_dir_all(item.path());
                }
            }
        }
        Ok(())
    }
}
fn stats_identity(name: &str) -> Option<(i64, i64, i32)> {
    let value = name.strip_prefix("g-")?;
    let (grant, tail) = value.split_once("-n-")?;
    let (node, rate) = tail.split_once("-m-")?;
    Some((grant.parse().ok()?, node.parse().ok()?, rate.parse().ok()?))
}
fn main() -> Result<()> {
    // Import legacy resource overrides before threads are started.
    astriva_protocol::compat::import_legacy_environment()?;
    let cli = Cli::parse();
    if let Some(operation) = cli.operation {
        return operations::execute(operation, &cli.config);
    }
    // Running the interactive shortcut without a command must never start another agent.
    let shortcut = std::env::args_os()
        .next()
        .is_some_and(|path| Path::new(&path).file_name() == Some("astriva".as_ref()));
    if shortcut {
        Cli::command().bin_name("astriva").print_help()?;
        println!();
        return Ok(());
    }
    let budget = resources::Budget::detect()?;
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(budget.workers)
        .max_blocking_threads(budget.workers.clamp(2, 16))
        .enable_all()
        .build()?
        .block_on(run(cli, budget))
}
async fn run(cli: Cli, budget: resources::Budget) -> Result<()> {
    let paused = operations::paused(&cli.config)?;
    let mut c: AgentConfig = serde_json::from_slice(&std::fs::read(cli.config)?)?;
    installation::resolve_legacy_defaults(&mut c);
    let url = reqwest::Url::parse(&c.controller)?;
    ensure!(
        url.scheme() == "https"
            && url.host_str().is_some()
            && url.path() == "/"
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "controller must be an HTTPS origin"
    );
    ensure!(
        c.token.len() == 64 && c.token.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid agent token"
    );
    let data = PathBuf::from(&c.data_dir);
    ensure!(data.is_absolute(), "data_dir must be absolute");
    private_dir(&data)?;
    let pending = load_pending(&data)?;
    eprintln!(
        "agent resource budget cpus={} memory_bytes={} queue_entries={} batch_entries={} workers={}",
        budget.cpus, budget.memory, budget.entries, budget.batch, budget.workers
    );
    let journal = journal::Journal::new(data.join("usage.json"), &pending);
    let stats_channel =
        tonic::transport::Endpoint::from_shared(format!("http://127.0.0.1:{}", c.stats_port))?
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(2))
            .connect_lazy();
    let core_version = match Command::new(&c.core_path).arg("version").output().await {
        Ok(v) if v.status.success() => String::from_utf8_lossy(&v.stdout).lines().next().unwrap_or("unknown").to_owned(),
        _ if paused => String::new(),
        _ => anyhow::bail!("sing-box missing"),
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .https_only(true)
        .build()?;
    let (doh_role, doh_receive) = tokio::sync::watch::channel(false);
    let mut doh_worker = if data.join("doh").is_dir() {
        Some(astriva_doh::worker::start(
            c.controller.clone(),
            c.token.clone(),
            data.clone(),
            (budget.memory / 1024 / 1024 / 4).clamp(64, 1024) as usize,
            doh_receive.clone(),
        ))
    } else {
        None
    };
    let transport = channel::Transport::new(&c, client.clone(), budget.entries.clamp(256, 32768));
    channel::relay(&c, transport.clone()).await?;
    let origin = c.controller.trim_end_matches('/');
    let network_tuning = tokio::fs::read(c.data_dir.clone() + "/network-tuning.json")
        .await
        .ok()
        .filter(|v| v.len() <= 8192)
        .and_then(|v| serde_json::from_slice::<astriva_protocol::NetworkTuning>(&v).ok());
    let mut r = Runtime {
        xray: xray::Runtime::new(&c, budget.entries).await?,
        applied_revision: String::new(),
        authorized_until: 0,
        protocols_supported: core_version
            .split_once("-yjunit.")
            .and_then(|(_, v)| v.split_whitespace().next())
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|v| v >= 5),
        shadowsocks_supported: core_version
            .split_once("-yjunit.")
            .and_then(|(_, v)| v.split_whitespace().next())
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|v| v >= 2),
        child: None,
        run_id: String::new(),
        hash: String::new(),
        revision: String::new(),
        pending,
        meter: meter::Meter::default(),
        data,
        stats_port: c.stats_port,
        clash_secret: uuid::Uuid::new_v4().to_string(),
        journal,
        stats_channel,
        stats_limit: budget
            .entries
            .saturating_mul(512)
            .clamp(4 * 1024 * 1024, 64 * 1024 * 1024),
    };
    let mut last = Instant::now() - Duration::from_secs(61);
    let mut lease = Duration::from_secs(60);
    let mut desired: Option<Desired> = None;
    let mut error = String::new();
    let mut reporting = ReportingHealth::default();
    let mut monitor_failed = false;
    let mut pacing = resources::Pacing::new(budget.batch);
    let mut report_started = Instant::now();
    let mut report_has_usage = false;
    let mut next_report = Instant::now();
    let mut next_idle = Instant::now();
    let mut pressure = false;
    let mut report_job = tokio::task::JoinSet::<(Vec<Usage>, Result<channel::Reply>)>::new();
    let mut device_job = tokio::task::JoinSet::new();
    let mut config_job = tokio::task::JoinSet::new();
    let mut inventory_job = tokio::task::JoinSet::new();
    let mut inventory = None;
    let mut inventory_generation = 0u64;
    let mut inventory_ack = 0u64;
    let mut inventory_sent = 0u64;
    let mut inventory_due = Instant::now();
    let mut configurations = transport.configuration.clone();
    let agent_started = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_secs(3));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    loop {
        let mut config = None;
        let mut report_due = false;
        let wake_at = if r.journal.has_ready() {
            next_report
        } else {
            next_report.max(next_idle)
        };
        let wake_at = wake_at.max(Instant::now() + transport.auth_retry_after());
        let sample = tokio::select! {
            result=inventory_job.join_next(),if !inventory_job.is_empty()=>{
                if let Some(Ok(value))=result {inventory=Some(value);inventory_generation=inventory_generation.saturating_add(1);}
                inventory_due=Instant::now()+Duration::from_secs(60);
                false
            },
            _=tick.tick()=>true,
            _=tokio::time::sleep_until(wake_at.into()), if report_job.is_empty()=>{report_due=true;false},
            result=r.journal.writes.join_next(), if !r.journal.writes.is_empty()=>{
                if let Some(done) = result { r.journal.completed(done, &r.pending); }
                false
            },
            _=term.recv()=>break,
            _=tokio::signal::ctrl_c()=>break,
            changed=configurations.changed()=>{
                if changed.is_err() {break;}
                config=configurations.borrow_and_update().clone();
                // Discard an older HTTP fallback response when a WSS push supersedes it.
                config_job=tokio::task::JoinSet::new();
                false
            },
            result=config_job.join_next(),if !config_job.is_empty()=>{
                if let Some(Ok(value))=result {config=value;}
                false
            },
            result=device_job.join_next(),if !device_job.is_empty()=>{
                monitor_failed = !matches!(result,Some(Ok(Ok(()))));
                if monitor_failed {error="设备监控暂不可用".into();r.stop().await;}
                false
            },
            result=report_job.join_next(),if !report_job.is_empty()=>{
                let mut accepted = false;
                match result {
                    Some(Ok((batch,Ok((status,response))))) if (200..300).contains(&status)=>{
                        if response["ok"].as_bool()==Some(true) {
                            r.meter.acknowledge(&mut r.pending, &batch);
                            r.xray.meter.acknowledge(&mut r.pending, &batch);
                            r.journal.acknowledge(&batch);
                            accepted = true;
                            inventory_ack=inventory_sent;
                            reporting.success();
                        } else {reporting.blocked=true;reporting.error="主控未确认流量入账，待确认计量已保留".into();}
                    },
                    Some(Ok((_,Ok((status,_)))))=>reporting.failure(reqwest::StatusCode::from_u16(status).ok()),
                    _=>reporting.failure(None),
                }
                if accepted {reporting.confirmed_batches=reporting.confirmed_batches.saturating_add(1);} else {reporting.failed_batches=reporting.failed_batches.saturating_add(1);}
                if report_has_usage { pacing.observe(accepted, report_started.elapsed(), pressure); }
                next_report = Instant::now() + if accepted && report_has_usage { pacing.delay } else { Duration::from_secs(3) };
                if !reporting.error.is_empty() {eprintln!("{}",reporting.error);}
                false
            }
        };
        if let Some(p) = config
            .filter(|p| !matches!(p.status, 200 | 304) || transport.auth_retry_after().is_zero())
        {
            match p.status {
                304 if desired.is_some() => last = p.received,
                200 => match serde_json::from_value::<Desired>(p.body) {
                    Ok(d) if d.lease_seconds > 0 && d.lease_seconds <= 60 => {
                        doh_role.send_replace(d.doh_server);
                        if d.doh_server
                            && doh_worker
                                .as_ref()
                                .is_none_or(|h: &tokio::task::JoinHandle<()>| h.is_finished())
                        {
                            doh_worker = Some(astriva_doh::worker::start(
                                c.controller.clone(),
                                c.token.clone(),
                                r.data.clone(),
                                (budget.memory / 1024 / 1024 / 4).clamp(64, 1024) as usize,
                                doh_receive.clone(),
                            ));
                        }
                        transport.authenticated_configuration();
                        last = p.received;
                        lease = Duration::from_secs(d.lease_seconds);
                        desired = Some(d);
                    }
                    _ => {
                        error = "主控配置格式不正确".into();
                        r.stop().await;
                        desired = None;
                    }
                },
                401 | 403 => {
                    transport.reject_authentication();
                    r.stop().await;
                    desired = None;
                    error = "被控令牌已撤销或服务器已停用".into();
                    doh_role.send_replace(false);
                    reporting.blocked = true;
                    report_job = tokio::task::JoinSet::new();
                    device_job = tokio::task::JoinSet::new();
                    config_job = tokio::task::JoinSet::new();
                }
                _ => {}
            }
        }
        if !transport.auth_retry_after().is_zero() {
            r.stop().await;
            desired = None;
            doh_role.send_replace(false);
            config_job = tokio::task::JoinSet::new();
            device_job = tokio::task::JoinSet::new();
        }
        if last.elapsed() > lease {
            r.stop().await;
            error = "与主控失联，授权租约已过期，节点已停止".into();
        }
        if !reporting.permits_running() {
            r.stop().await;
        }
        if sample {
            if inventory_job.is_empty() && Instant::now() >= inventory_due {
                inventory_job.spawn(inventory::collect(inventory.clone()));
            }
            pressure = resources::pressure();
            if r.child.is_none() && r.xray.child.is_none() {
                monitor_failed = false;
            }
            if r.child.is_some() || r.xray.child.is_some() {
                if r.collect().await.is_err() {
                    monitor_failed = true;
                    error = "流量统计暂不可用".into();
                    r.stop().await;
                } else {
                    monitor_failed = false;
                }
            }
            if (r.child.is_some() || r.xray.child.is_some())
                && device_job.is_empty()
            {
                device_job.spawn(xray::devices(
                    r.child.is_some().then(|| r.clash_secret.clone()),
                    r.xray.child.is_some().then(|| r.xray.control.clone()),
                    transport.clone(),
                ));
            }
            if !transport.control_connected()
                && config_job.is_empty()
                && transport.auth_retry_after().is_zero()
            {
                let http = client.clone();
                let token = c.token.clone();
                let endpoint = format!("{origin}/api/agent/config");
                let revision = desired
                    .as_ref()
                    .map(|d| d.revision.clone())
                    .unwrap_or_default();
                config_job.spawn(async move {
                    let response = http
                        .get(endpoint)
                        .bearer_auth(token)
                        .header("if-none-match", revision)
                        .send()
                        .await
                        .ok()?;
                    let status = response.status().as_u16();
                    let body = if status == 304 {
                        serde_json::Value::Null
                    } else {
                        response.json().await.ok()?
                    };
                    Some(channel::Configuration {
                        status,
                        body,
                        received: Instant::now(),
                    })
                });
            }
        }
        r.journal.track(&r.pending);
        r.journal.schedule(&r.pending);
        if report_job.is_empty()
            && transport.auth_retry_after().is_zero()
            && Instant::now() >= next_report
            && (r.journal.has_ready()
                || ((sample || report_due)
                    && Instant::now() >= next_idle
                    && (r.pending.is_empty() || !r.journal.healthy())))
        {
            let batch = r.journal.batch(pacing.batch);
            report_has_usage = !batch.is_empty();
            report_started = Instant::now();
            next_idle = report_started + Duration::from_secs(3);
            inventory_sent = inventory_generation;
            let hb = Heartbeat {
                doh_capable: true,
                inventory: if inventory_generation > inventory_ack {
                    inventory.clone()
                } else {
                    None
                },
                report_queue: Some(astriva_protocol::ReportQueue {
                    pending_entries: r.pending.len().min(u32::MAX as usize) as u32,
                    durable_entries: r.journal.ready_count().min(u32::MAX as usize) as u32,
                    sending_entries: batch.len().min(u32::MAX as usize) as u32,
                    oldest_unacked_seconds: r.journal.oldest_seconds().min(u32::MAX as u64) as u32,
                    write_in_progress: !r.journal.writes.is_empty(),
                    persistence_healthy: r.journal.healthy(),
                    confirmed_batches: reporting.confirmed_batches,
                    failed_batches: reporting.failed_batches,
                    uptime_seconds: agent_started.elapsed().as_secs().min(u32::MAX as u64) as u32,
                }),
                network_tuning: network_tuning.clone(),
                version: env!("CARGO_PKG_VERSION").into(),
                core_version: core_version.clone(),
                xray_version: r.xray.version.clone(),
                revision: r.applied_revision.clone(),
                running: !r.applied_revision.is_empty()
                    && r.child
                        .as_mut()
                        .is_none_or(|c| c.try_wait().is_ok_and(|v| v.is_none()))
                    && r.xray
                        .child
                        .as_mut()
                        .is_none_or(|c| c.try_wait().is_ok_and(|v| v.is_none())),
                error: heartbeat_error(
                    &heartbeat_error(&error, &r.xray.waiting),
                    &reporting.error,
                ),
                usage: batch.clone(),
                timestamp: now(),
            };
            let sender = transport.clone();
            report_job.spawn(async move {
                let result = sender
                    .request("heartbeat", serde_json::to_value(hb).unwrap())
                    .await;
                (batch, result)
            });
        }
        if report_due && report_job.is_empty() {
            next_idle = Instant::now() + Duration::from_secs(3);
        }
        if !r.journal.healthy() {
            r.stop().await;
            error = "流量日志未及时持久化，节点已停止等待存储恢复".into();
        }
        if !r.journal.delivery_healthy() {
            r.stop().await;
            error = "部分流量计量超过 60 秒未确认进展，节点已停止等待补报".into();
        }
        if r.pending.len() > budget.entries {
            r.stop().await;
            error = "待上报流量积压，节点已停止".into();
        }
        if last.elapsed() <= lease
            && reporting.permits_running()
            && !monitor_failed
            && r.pending.len() <= budget.entries
            && r.journal.healthy()
            && r.journal.delivery_healthy()
            && let Some(d) = &desired
        {
            if paused {
                if error != "代理内核已在节点本机停用" {
                    error = "代理内核已在节点本机停用".into();
                }
                continue;
            }
            match r.apply(&c, d, last + lease).await {
                Ok(()) => error.clear(),
                Err(e) => {
                    error = e.to_string();
                    r.stop().await;
                }
            }
        }
    }
    report_job.abort_all();
    device_job.abort_all();
    config_job.abort_all();
    r.stop().await;
    r.journal.shutdown(r.pending).await?;
    doh_role.send_replace(false);
    drop(doh_role);
    if let Some(handle) = doh_worker {
        let _ = tokio::time::timeout(Duration::from_secs(12), handle).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn core_hash_ignores_labels_and_deadlines_but_preserves_authorization_changes() {
        let node:astriva_protocol::Node=serde_json::from_value(json!({"id":1,"name":"one","port":443,"server_name":"example.test","cert_mode":"self_signed","cert_domain":"example.test","acme_email":"","certificate":"cert","private_key":"key","padding":[],"users":[{"grant_id":1,"user_id":1,"password":"secret","expires_at":100}]})).unwrap();
        let mut nodes = vec![node];
        let before = serde_json::to_value(&nodes).unwrap();
        let initial = configuration_hash(&mut nodes).unwrap();
        assert_eq!(serde_json::to_value(&nodes).unwrap(), before);
        nodes[0].name = "renamed".into();
        nodes[0].users[0].expires_at = 200;
        assert_eq!(configuration_hash(&mut nodes).unwrap(), initial);
        assert_eq!(nodes[0].users[0].expires_at, 200);
        nodes[0].rate_schedule = serde_json::from_value(json!({"enabled":true,"windows":[{"start":"22:00","end":"06:00","multiplier_bps":5000}]})).unwrap();
        assert_eq!(configuration_hash(&mut nodes).unwrap(), initial);
        assert!(nodes[0].rate_schedule.enabled);
        nodes[0].multiplier_bps = 15000;
        assert_ne!(configuration_hash(&mut nodes).unwrap(), initial);
        nodes[0].multiplier_bps = 10000;
        nodes[0].users[0].password = "rotated".into();
        assert_ne!(configuration_hash(&mut nodes).unwrap(), initial);
        nodes[0].users.clear();
        assert_ne!(configuration_hash(&mut nodes).unwrap(), initial);
    }

    #[test]
    fn acknowledgement_preserves_newer_samples_and_suppresses_idle_counters() {
        let mut pending = Vec::new();
        let mut ack = HashMap::new();
        assert!(merge_counters(
            &mut pending,
            &ack,
            "run-a",
            BTreeMap::from([((1, 2, 12500), (100, 200))])
        ));
        let batch = pending.clone();
        assert!(merge_counters(
            &mut pending,
            &ack,
            "run-a",
            BTreeMap::from([((1, 2, 12500), (110, 200))])
        ));
        acknowledge(&mut pending, &mut ack, "run-a", &batch);
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].upload, 110);
        let batch = pending.clone();
        acknowledge(&mut pending, &mut ack, "run-a", &batch);
        assert!(pending.is_empty());
        assert!(!merge_counters(
            &mut pending,
            &ack,
            "run-a",
            BTreeMap::from([((1, 2, 12500), (110, 200))])
        ));
        ack.clear(); // A core restart uses a new run and resets the volatile cache.
        assert!(merge_counters(
            &mut pending,
            &ack,
            "run-b",
            BTreeMap::from([((1, 2, 12500), (10, 20))])
        ));
        acknowledge(&mut pending, &mut ack, "run-b", &batch);
        assert!(ack.is_empty()); // An old-run acknowledgement cannot suppress new-run bytes.
        assert_eq!(pending.len(), 1);
    }

    #[test]
    fn heartbeat_error_obeys_utf8_byte_limit() {
        let value = heartbeat_error(&"错🛑".repeat(500), "上报失败");
        assert!(value.len() <= 2000);
        assert!(value.len() > 1990);
        assert_eq!(heartbeat_error("", "上报失败"), "上报失败");
        assert_eq!(
            heartbeat_error("配置失败", "上报失败"),
            "配置失败；上报失败"
        );
    }

    #[test]
    fn reporting_requires_ack_and_stops_on_rejection_or_expiry() {
        let mut h = ReportingHealth::default();
        assert!(!h.permits_running());
        h.success();
        assert!(h.permits_running());
        for status in [400, 401, 403, 413] {
            h.failure(Some(reqwest::StatusCode::from_u16(status).unwrap()));
            assert!(!h.permits_running());
            assert!(h.error.contains(&status.to_string()));
            // A transient error must not erase an earlier hard rejection.
            h.failure(Some(reqwest::StatusCode::INTERNAL_SERVER_ERROR));
            assert!(!h.permits_running());
            h.success();
            assert!(h.permits_running());
            assert!(h.error.is_empty());
        }
        for status in [
            None,
            Some(reqwest::StatusCode::TOO_MANY_REQUESTS),
            Some(reqwest::StatusCode::SERVICE_UNAVAILABLE),
        ] {
            h.success();
            h.failure(status);
            assert!(h.permits_running());
            h.accepted = Some(Instant::now() - Duration::from_secs(61));
            assert!(!h.permits_running());
            assert!(!h.error.is_empty());
        }
    }

    #[test]
    fn corrupt_journal_is_never_overwritten_or_moved() {
        let dir = std::env::temp_dir().join(format!("astriva-journal-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        assert!(load_pending(&dir).unwrap().is_empty());
        let original = b"[{\"upload\":1048576,";
        std::fs::write(dir.join("usage.json"), original).unwrap();
        assert!(load_pending(&dir).is_err());
        assert_eq!(std::fs::read(dir.join("usage.json")).unwrap(), original);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::write(dir.join("usage.json"), b"[]").unwrap();
        assert!(load_pending(&dir).unwrap().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
