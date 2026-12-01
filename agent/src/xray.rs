//! Independent core lifecycle; the parent owns the shared durable usage journal.
use super::*;
use serde_json::Value;
use astriva_protocol::nodes as o;

pub struct Runtime {
    pub child: Option<Child>,
    pub run_id: String,
    pub meter: meter::Meter,
    pub version: String,
    pub waiting: String,
    pub control: PathBuf,
    data: PathBuf,
    hash: String,
    revision: String,
    until: i64,
    stats: tonic::transport::Channel,
    limit: usize,
}
impl Runtime {
    pub async fn new(c: &AgentConfig, entries: usize) -> Result<Self> {
        let data = PathBuf::from(&c.data_dir).join("xray");
        private_dir(&data)?;
        let version = match tokio::time::timeout(
            Duration::from_secs(5),
            Command::new(&c.xray_path)
                .arg("version")
                .kill_on_drop(true)
                .output(),
        )
        .await
        {
            Ok(Ok(v)) if v.status.success() => String::from_utf8_lossy(&v.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .to_owned(),
            _ => String::new(),
        };
        Ok(Self {
            child: None,
            run_id: String::new(),
            meter: meter::Meter::default(),
            version,
            waiting: String::new(),
            control: data.join("control.sock"),
            data,
            hash: String::new(),
            revision: String::new(),
            until: 0,
            stats: tonic::transport::Endpoint::from_static("http://127.0.0.1:19093")
                .connect_timeout(Duration::from_secs(2))
                .timeout(Duration::from_secs(2))
                .connect_lazy(),
            limit: entries
                .saturating_mul(512)
                .clamp(4 * 1024 * 1024, 64 * 1024 * 1024),
        })
    }
    pub async fn collect(
        &mut self,
        pending: &mut Vec<Usage>,
        journal: &mut journal::Journal,
    ) -> Result<()> {
        if self.child.is_none() {
            return Ok(());
        }
        let mut grpc =
            tonic::client::Grpc::new(self.stats.clone()).max_decoding_message_size(self.limit);
        grpc.ready().await?;
        let response: tonic::Response<Stats> = grpc
            .unary(
                tonic::Request::new(Query {
                    pattern: "user>>>".into(),
                    reset: false,
                    patterns: vec![],
                    regexp: false,
                }),
                tonic::codegen::http::uri::PathAndQuery::from_static(
                    "/xray.app.stats.command.StatsService/QueryStats",
                ),
                tonic::codec::ProstCodec::default(),
            )
            .await?;
        let mut counters = Counters::new();
        for stat in response.into_inner().stat {
            let fields = stat.name.split(">>>").collect::<Vec<_>>();
            if fields.len() != 4 || fields[0] != "user" || fields[2] != "traffic" {
                continue;
            }
            if let Some(id) = stats_identity(fields[1]) {
                let pair = counters.entry(id).or_default();
                match fields[3] {
                    "uplink" => pair.0 = stat.value.max(0),
                    "downlink" => pair.1 = stat.value.max(0),
                    _ => {}
                }
            }
        }
        if self.meter.observe(pending, &self.run_id, counters, now()) {
            journal.dirty(true);
        }
        Ok(())
    }
    pub fn authorized_until(&self) -> i64 {
        if self.child.is_some() {
            self.until
        } else {
            i64::MAX
        }
    }
    pub async fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill().await;
            let _ = c.wait().await;
        }
        self.hash.clear();
        self.revision.clear();
        self.waiting.clear();
        self.until = 0;
    }
    pub async fn apply(
        &mut self,
        c: &AgentConfig,
        d: &Desired,
        deadline: Instant,
        pending: &mut Vec<Usage>,
        journal: &mut journal::Journal,
    ) -> Result<()> {
        if let Some(child) = &mut self.child
            && child.try_wait()?.is_some()
        {
            self.child = None;
            self.hash.clear();
        }
        let checked = now();
        if self.child.is_some() && self.revision == d.revision && checked < self.until {
            return Ok(());
        }
        self.collect(pending, journal).await?;
        self.meter.configure(&d.nodes)?;
        let mut nodes = d.nodes.clone();
        for n in &mut nodes {
            n.users.retain(|u| u.expires_at > checked);
        }
        nodes.retain(|n| !n.users.is_empty());
        if nodes.is_empty() {
            let _ = self.collect(pending, journal).await;
            self.stop().await;
            self.waiting.clear();
            return Ok(());
        }
        ensure!(
            self.version.contains("-yjunit.1"),
            "请安装配套 Astriva Xray 内核后使用扩展协议"
        );
        let hash = configuration_hash(&mut nodes)?;
        let until = nodes
            .iter()
            .flat_map(|n| &n.users)
            .map(|u| u.expires_at)
            .min()
            .unwrap_or(i64::MAX);
        if self.child.is_some() && hash == self.hash && checked < self.until {
            self.until = until;
            self.revision = d.revision.clone();
            return Ok(());
        }
        let generation = self.data.join("generations").join(&hash);
        private_dir(&generation)?;
        let mut inbounds = vec![];
        let mut routes = vec![
            json!({"type":"field","ip":["0.0.0.0/8","10.0.0.0/8","100.64.0.0/10","127.0.0.0/8","169.254.0.0/16","172.16.0.0/12","192.0.0.0/24","192.168.0.0/16","198.18.0.0/15","224.0.0.0/4","240.0.0.0/4","::/128","::1/128","fc00::/7","fe80::/10","ff00::/8"],"outboundTag":"block"}),
        ];
        let mut audit = serde_json::Map::new();
        for n in &nodes {
            o::validate(&n.protocol, &n.protocol_options, &n.cert_mode)
                .map_err(anyhow::Error::msg)?;
            ensure!(
                n.id > 0 && n.port > 0 && ![19091, 19092, 19093].contains(&n.port),
                "invalid Xray node port"
            );
            let tls = match n.cert_mode.as_str() {
                "none" => json!({}),
                "reality" => {
                    json!({"target":format!("{}:{}",o::string(&n.protocol_options,"reality_server"),o::number(&n.protocol_options,"reality_port")),"serverNames":[n.server_name],"privateKey":o::string(&n.protocol_options,"reality_private_key"),"shortIds":[o::string(&n.protocol_options,"reality_short_id")],"maxTimeDiff":o::number(&n.protocol_options,"reality_max_time_difference")*1000})
                }
                mode => {
                    let (cert, key) = if mode == "acme" {
                        ensure!(
                            o::host(&n.cert_domain) && !n.cert_domain.contains('/'),
                            "invalid ACME domain"
                        );
                        let root = PathBuf::from(&c.data_dir)
                            .join("acme/certificates/acme-v02.api.letsencrypt.org-directory")
                            .join(n.cert_domain.to_lowercase());
                        let pair = (
                            root.join(format!("{}.crt", n.cert_domain.to_lowercase())),
                            root.join(format!("{}.key", n.cert_domain.to_lowercase())),
                        );
                        if !pair.0.is_file() || !pair.1.is_file() {
                            let _ = self.collect(pending, journal).await;
                            self.stop().await;
                            self.waiting = "Xray 等待 ACME 证书，检查域名解析与验证端口 80".into();
                            return Ok(());
                        }
                        pair
                    } else {
                        let pair = (
                            generation.join(format!("{}.crt", n.id)),
                            generation.join(format!("{}.key", n.id)),
                        );
                        atomic(&pair.0, n.certificate.as_bytes())?;
                        atomic(&pair.1, n.private_key.as_bytes())?;
                        pair
                    };
                    let mut v = json!({"certificates":[{"certificateFile":cert,"keyFile":key,"oneTimeLoading":false}],"minVersion":"1.2"});
                    for (key, target) in [("tls_min", "minVersion"), ("tls_max", "maxVersion")] {
                        let value = o::string(&n.protocol_options, key);
                        if !value.is_empty() {
                            v[target] = json!(value);
                        }
                    }
                    let alpn = o::string(&n.protocol_options, "alpn");
                    if !alpn.is_empty() {
                        v["alpn"] = json!(alpn.split(',').map(str::trim).collect::<Vec<_>>());
                    }
                    v
                }
            };
            inbounds.push(astriva_protocol::xray::inbound(n, tls));
            let mut patterns = vec![];
            for rule in &n.rules {
                let values = rule["values"].as_array().context("invalid audit values")?;
                let mut r = json!({"type":"field","inboundTag":[format!("node-{}",n.id)],"outboundTag":"block"});
                match rule["kind"].as_str() {
                    Some("payload_regex") => {
                        for v in values {
                            patterns.push(v.as_str().context("invalid audit pattern")?);
                        }
                        continue;
                    }
                    Some("port") => {
                        let ports = values
                            .iter()
                            .map(|v| {
                                v.as_str()
                                    .and_then(|v| v.parse::<u16>().ok())
                                    .filter(|v| *v > 0)
                                    .context("invalid audit port")
                            })
                            .collect::<Result<Vec<_>>>()?;
                        r["port"] = json!(
                            ports
                                .iter()
                                .map(u16::to_string)
                                .collect::<Vec<_>>()
                                .join(",")
                        );
                    }
                    Some(kind @ ("domain" | "domain_suffix" | "domain_regex")) => {
                        let prefix = match kind {
                            "domain" => "full:",
                            "domain_suffix" => "domain:",
                            _ => "regexp:",
                        };
                        r["domain"] = json!(
                            values
                                .iter()
                                .map(|v| v
                                    .as_str()
                                    .map(|v| format!("{prefix}{v}"))
                                    .context("invalid audit domain"))
                                .collect::<Result<Vec<_>>>()?
                        );
                    }
                    _ => anyhow::bail!("invalid audit rule"),
                }
                routes.push(r);
            }
            ensure!(patterns.len() <= 64, "too many audit patterns");
            audit.insert(n.id.to_string(), json!(patterns));
        }
        // Dedicated loopback API, no public handler or unauthenticated proxy inbound.
        let config = json!({"log":{"loglevel":"warning","access":"none"},"api":{"tag":"api","listen":"127.0.0.1:19093","services":["StatsService"]},"stats":{},"policy":{"levels":{"0":{"handshake":10,"statsUserUplink":true,"statsUserDownlink":true}}},"inbounds":inbounds,"outbounds":[{"tag":"direct","protocol":"freedom","settings":{"finalRules":[{"action":"block","ip":routes[0]["ip"]}]},"streamSettings":{"sockopt":{"domainStrategy":"UseIP"}}},{"tag":"block","protocol":"blackhole"}],"routing":{"domainStrategy":"IPOnDemand","rules":routes}});
        let candidate = generation.join("config.json");
        let audit_file = generation.join("audit.json");
        atomic(&candidate, &serde_json::to_vec_pretty(&config)?)?;
        atomic(&audit_file, &serde_json::to_vec(&audit)?)?;
        let check = tokio::time::timeout(
            Duration::from_secs(10),
            Command::new(&c.xray_path)
                .args(["run", "-test", "-config"])
                .arg(&candidate)
                .kill_on_drop(true)
                .output(),
        )
        .await??;
        ensure!(
            check.status.success(),
            "Xray 配置校验失败，请检查协议、传输与证书参数"
        );
        let _ = self.collect(pending, journal).await;
        self.stop().await;
        ensure!(
            Instant::now() < deadline && until > now(),
            "配置检查期间授权过期"
        );
        self.run_id = uuid::Uuid::new_v4().to_string();
        self.meter.reset();
        self.child = Some(
            Command::new(&c.xray_path)
                .args(["run", "-config"])
                .arg(&candidate)
                .env(
                    "YJUNIT_ADMISSION_SOCKET",
                    PathBuf::from(&c.data_dir).join("admission.sock"),
                )
                .env("YJUNIT_AGENT_TOKEN", &c.token)
                .env("YJUNIT_CONTROL_SOCKET", &self.control)
                .env("YJUNIT_AUDIT_FILE", &audit_file)
                .current_dir(&self.data)
                .stdin(Stdio::null())
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit())
                .kill_on_drop(true)
                .spawn()?,
        );
        tokio::time::sleep(Duration::from_millis(400)).await;
        ensure!(
            self.child.as_mut().unwrap().try_wait()?.is_none(),
            "Xray 启动失败，请检查端口与证书"
        );
        self.hash = hash.clone();
        self.revision = d.revision.clone();
        self.until = until;
        self.waiting.clear();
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

pub async fn devices(
    sb: Option<String>,
    xr: Option<PathBuf>,
    transport: channel::Transport,
) -> Result<()> {
    let mut sources = vec![];
    if let Some(secret) = sb {
        sources.push((
            reqwest::Client::builder()
                .timeout(Duration::from_secs(3))
                .no_proxy()
                .build()?,
            "http://127.0.0.1:19092".to_owned(),
            secret,
        ));
    }
    if let Some(path) = xr {
        sources.push((
            reqwest::Client::builder()
                .unix_socket(path)
                .timeout(Duration::from_secs(3))
                .no_proxy()
                .build()?,
            "http://localhost".to_owned(),
            String::new(),
        ));
    }
    let mut snapshots = vec![];
    let mut devices = std::collections::BTreeSet::new();
    for (client, url, secret) in &sources {
        let value: Value = client
            .get(format!("{url}/connections"))
            .bearer_auth(secret)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let connections = value["connections"]
            .as_array()
            .context("invalid device snapshot")?
            .clone();
        for v in &connections {
            if let Some((g, n, _)) = v["metadata"]["user"].as_str().and_then(stats_identity)
                && let Some(ip) = v["metadata"]["sourceIP"].as_str()
            {
                devices.insert((g, n, ip.to_string()));
            }
        }
        snapshots.push(connections);
    }
    let report = json!({"devices":devices.iter().map(|(g,n,ip)|json!({"grant_id":g,"node_id":n,"ip":ip})).collect::<Vec<_>>()});
    if let Ok((200, response)) = transport.request("devices", report).await
        && let Some(denied) = response["denied"].as_array()
    {
        for ((client, url, secret), connections) in sources.iter().zip(snapshots) {
            for v in connections {
                if denied.iter().any(|d| {
                    v["metadata"]["user"]
                        .as_str()
                        .and_then(stats_identity)
                        .is_some_and(|(g, _, _)| Some(g) == d["grant_id"].as_i64())
                        && d["ip"] == v["metadata"]["sourceIP"]
                }) {
                    let id = v["id"].as_str().context("missing connection ID")?;
                    ensure!(
                        !id.is_empty()
                            && id.len() <= 64
                            && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'),
                        "invalid connection ID"
                    );
                    client
                        .delete(format!("{url}/connections/{id}"))
                        .bearer_auth(secret)
                        .send()
                        .await?
                        .error_for_status()?;
                }
            }
        }
    }
    Ok(())
}
