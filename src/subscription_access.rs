//! Subscription-only access policy. Client-provided geography headers are ignored.
use crate::{Api, App, Error, auth, bad, client_ip};
use axum::{
    Json,
    body::to_bytes,
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, StatusCode},
};
use chrono::Utc;
use ipnet::IpNet;
use maxminddb::{Reader, geoip2};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{Mutex as AsyncMutex, OwnedSemaphorePermit, Semaphore};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub ua_allow: Vec<String>,
    pub ua_deny: Vec<String>,
    pub ip_allow: Vec<String>,
    pub ip_deny: Vec<String>,
    pub country_allow: Vec<String>,
    pub country_deny: Vec<String>,
    pub probe_protection: bool,
    pub per_ip_minute: u32,
    pub failed_per_ip_minute: u32,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            ua_allow: vec![],
            ua_deny: vec![],
            ip_allow: vec![],
            ip_deny: vec![],
            country_allow: vec![],
            country_deny: vec![],
            probe_protection: false,
            per_ip_minute: 300,
            failed_per_ip_minute: 30,
        }
    }
}
struct Policy {
    config: Config,
    version: i64,
    allow: Vec<IpNet>,
    deny: Vec<IpNet>,
    geo: Option<Reader<Vec<u8>>>,
    asn: Option<Reader<Vec<u8>>>,
}
struct Counter {
    start: Instant,
    requests: u32,
    failed: u32,
}
pub struct Cache {
    policy: AsyncMutex<Option<(Instant, Arc<Policy>)>>,
    counters: Mutex<HashMap<IpAddr, Counter>>,
    prune: Mutex<Instant>,
    slots: Arc<Semaphore>,
    pub(crate) updates: Arc<Semaphore>,
}
impl Cache {
    pub fn new() -> Self {
        Self {
            policy: AsyncMutex::new(None),
            counters: Mutex::new(HashMap::new()),
            prune: Mutex::new(Instant::now()),
            updates: Arc::new(Semaphore::new(1)),
            slots: Arc::new(Semaphore::new(128)),
        }
    }
}
fn denied() -> Error {
    Error(StatusCode::NOT_FOUND, "订阅不可用".into())
}
pub(crate) fn normalize(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v) => v.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        _ => ip,
    }
}
pub(crate) fn network(value: &str) -> Api<IpNet> {
    if let Ok(ip) = value.parse::<IpAddr>() {
        return Ok(IpNet::from(normalize(ip)));
    }
    let net: IpNet = value
        .parse()
        .map_err(|_| bad("IP 规则需要有效的 IPv4、IPv6 或 CIDR 网段"))?;
    // A mapped prefix is normalized with the same identity as incoming IPv4.
    if let IpNet::V6(n) = net
        && let Some(ip) = n.addr().to_ipv4_mapped()
    {
        if n.prefix_len() < 96 {
            return Err(bad("IPv4 映射网段前缀必须至少为 96"));
        }
        return IpNet::new(ip.into(), n.prefix_len() - 96)
            .map(|v| v.trunc())
            .map_err(|_| bad("IP 网段无效"));
    }
    Ok(net.trunc())
}
pub(crate) const COUNTRY_CODES: &str = "AD AE AF AG AI AL AM AO AQ AR AS AT AU AW AX AZ BA BB BD BE BF BG BH BI BJ BL BM BN BO BQ BR BS BT BV BW BY BZ CA CC CD CF CG CH CI CK CL CM CN CO CR CU CV CW CX CY CZ DE DJ DK DM DO DZ EC EE EG EH ER ES ET FI FJ FK FM FO FR GA GB GD GE GF GG GH GI GL GM GN GP GQ GR GS GT GU GW GY HK HM HN HR HT HU ID IE IL IM IN IO IQ IR IS IT JE JM JO JP KE KG KH KI KM KN KP KR KW KY KZ LA LB LC LI LK LR LS LT LU LV LY MA MC MD ME MF MG MH MK ML MM MN MO MP MQ MR MS MT MU MV MW MX MY MZ NA NC NE NF NG NI NL NO NP NR NU NZ OM PA PE PF PG PH PK PL PM PN PR PS PT PW PY QA RE RO RS RU RW SA SB SC SD SE SG SH SI SJ SK SL SM SN SO SR SS ST SV SX SY SZ TC TD TF TG TH TJ TK TL TM TN TO TR TT TV TW TZ UA UG UM US UY UZ VA VC VE VG VI VN VU WF WS YE YT ZA ZM ZW";
fn validate(c: &mut Config) -> Api<()> {
    if !(10..=10000).contains(&c.per_ip_minute) || !(3..=1000).contains(&c.failed_per_ip_minute) {
        return Err(bad("订阅限流数值超出范围"));
    }
    for values in [&mut c.ua_allow, &mut c.ua_deny] {
        if values.len() > 100 {
            return Err(bad("每组 UA 规则最多 100 条"));
        }
        for v in values.iter_mut() {
            *v = v.trim().to_lowercase();
            if v.is_empty() || v.len() > 128 || v.chars().any(char::is_control) {
                return Err(bad("UA 规则需为 1–128 字节文本"));
            }
        }
        values.sort();
        values.dedup();
    }
    for values in [&mut c.ip_allow, &mut c.ip_deny] {
        if values.len() > 1000 {
            return Err(bad("每组 IP 规则最多 1000 条"));
        }
        for v in values.iter_mut() {
            *v = network(v.trim())?.to_string();
        }
        values.sort();
        values.dedup();
    }
    for values in [&mut c.country_allow, &mut c.country_deny] {
        if values.len() > 250 {
            return Err(bad("地区规则过多"));
        }
        for v in values.iter_mut() {
            *v = v.trim().to_ascii_uppercase();
            if v.len() != 2 || !COUNTRY_CODES.split_whitespace().any(|code| code == v) {
                return Err(bad("地区需使用两位 ISO 国家或地区代码"));
            }
        }
        values.sort();
        values.dedup();
    }
    Ok(())
}
impl Policy {
    fn country(&self, ip: IpAddr) -> Option<String> {
        self.geo
            .as_ref()?
            .lookup::<geoip2::Country>(ip)
            .ok()??
            .country?
            .iso_code
            .map(str::to_owned)
    }
    fn rejects(&self, ip: IpAddr, ua: &str, country: Option<&str>) -> Option<&'static str> {
        let c = &self.config;
        let ua = ua.to_lowercase();
        if c.ua_deny.iter().any(|v| ua.contains(v)) {
            Some("ua_deny")
        } else if self.deny.iter().any(|v| v.contains(&ip)) {
            Some("ip_deny")
        } else if country.is_some_and(|v| c.country_deny.iter().any(|s| s == v)) {
            Some("country_deny")
        } else if !c.ua_allow.is_empty() && !c.ua_allow.iter().any(|v| ua.contains(v)) {
            Some("ua_allow")
        } else if !self.allow.is_empty() && !self.allow.iter().any(|v| v.contains(&ip)) {
            Some("ip_allow")
        } else if !c.country_allow.is_empty()
            && !country.is_some_and(|v| c.country_allow.iter().any(|s| s == v))
        {
            Some("country_allow")
        } else {
            None
        }
    }
    fn accepts(&self, ip: IpAddr, ua: &str, country: Option<&str>) -> bool {
        self.rejects(ip, ua, country).is_none()
    }
}
async fn policy(s: &App) -> Api<Arc<Policy>> {
    let mut cache = s.subscription_access.policy.lock().await;
    if let Some((at, p)) = &*cache
        && at.elapsed() < Duration::from_secs(1)
    {
        return Ok(p.clone());
    }
    let previous = cache.as_ref().map(|(_, p)| p.version).unwrap_or(-1);
    let row=sqlx::query("SELECT config,version,CASE WHEN version<>$1 THEN geo_data ELSE NULL END AS geo_data,CASE WHEN version<>$1 THEN asn_data ELSE NULL END AS asn_data FROM subscription_access")
        .bind(previous).fetch_one(&s.db).await?;
    if previous == row.get::<i64, _>("version") {
        let p = cache.as_ref().unwrap().1.clone();
        *cache = Some((Instant::now(), p.clone()));
        return Ok(p);
    }
    let mut c: Config =
        serde_json::from_value(row.get("config")).map_err(|_| bad("订阅防火墙配置无法读取"))?;
    validate(&mut c)?;
    let bytes: Option<Vec<u8>> = row.get("geo_data");
    let geo = bytes
        .map(Reader::from_source)
        .transpose()
        .map_err(|_| bad("地区数据库无法读取"))?;
    if (!c.country_allow.is_empty() || !c.country_deny.is_empty()) && geo.is_none() {
        return Err(bad("地区数据库未安装"));
    }
    let asn = row
        .get::<Option<Vec<u8>>, _>("asn_data")
        .map(Reader::from_source)
        .transpose()
        .map_err(|_| bad("ASN 数据库无法读取"))?;
    let p = Arc::new(Policy {
        allow: c.ip_allow.iter().map(|v| network(v)).collect::<Api<_>>()?,
        deny: c.ip_deny.iter().map(|v| network(v)).collect::<Api<_>>()?,
        config: c,
        version: row.get("version"),
        geo,
        asn,
    });
    *cache = Some((Instant::now(), p.clone()));
    Ok(p)
}
// Share the in-memory MMDB reader, not subscription access decisions.
pub struct Geography(Arc<Policy>);
impl Geography {
    pub fn ready(&self) -> bool {
        self.0.geo.is_some()
    }
    pub fn asn_ready(&self) -> bool {
        self.0.asn.is_some()
    }
    pub fn asn(&self, ip: &str) -> Option<u32> {
        let ip = normalize(ip.parse().ok()?);
        self.0
            .asn
            .as_ref()?
            .lookup::<geoip2::Asn>(ip)
            .ok()??
            .autonomous_system_number
    }
    pub fn location(&self, ip: &str) -> Option<GeoLocation> {
        let ip = normalize(ip.parse().ok()?);
        let record = self
            .0
            .geo
            .as_ref()
            .and_then(|g| g.lookup::<geoip2::City>(ip).ok().flatten());
        let network = self
            .0
            .asn
            .as_ref()
            .and_then(|g| g.lookup::<geoip2::Asn>(ip).ok().flatten());
        if record.is_none() && network.is_none() {
            return None;
        }
        let country = record
            .as_ref()
            .and_then(|r| r.country.as_ref())
            .and_then(|c| c.iso_code)
            .filter(|code| COUNTRY_CODES.split_whitespace().any(|v| v == *code))
            .map(str::to_owned);
        let region = record
            .as_ref()
            .and_then(|r| r.subdivisions.as_ref())
            .and_then(|v| v.first())
            .and_then(|v| local_name(v.names.as_ref()));
        let city = record
            .as_ref()
            .and_then(|r| r.city.as_ref())
            .and_then(|v| local_name(v.names.as_ref()));
        let asn = network.as_ref().and_then(|n| n.autonomous_system_number);
        let network_organization = network
            .and_then(|n| n.autonomous_system_organization)
            .map(str::to_owned);
        Some(GeoLocation {
            country,
            region,
            city,
            asn,
            network_organization,
        })
    }
    pub fn country(&self, ip: &str) -> Option<String> {
        self.0
            .country(normalize(ip.parse().ok()?))
            .filter(|code| COUNTRY_CODES.split_whitespace().any(|v| v == code))
    }
}
#[derive(Serialize)]
pub struct GeoLocation {
    country: Option<String>,
    region: Option<String>,
    city: Option<String>,
    asn: Option<u32>,
    network_organization: Option<String>,
}
fn local_name(names: Option<&std::collections::BTreeMap<&str, &str>>) -> Option<String> {
    let names = names?;
    names
        .get("zh-CN")
        .or_else(|| names.get("en"))
        .filter(|v| !v.is_empty())
        .map(|v| (*v).to_owned())
}
pub async fn geography(s: &App) -> Api<Geography> {
    Ok(Geography(policy(s).await?))
}

pub struct Guard {
    pub ip: IpAddr,
    _permit: OwnedSemaphorePermit,
}
pub async fn check(s: &App, h: &HeaderMap, peer: SocketAddr, reason: &mut String) -> Api<Guard> {
    let permit = s
        .subscription_access
        .slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| {
            *reason = "capacity".into();
            denied()
        })?;
    let ip = normalize(client_ip(s, h, peer).parse().map_err(|_| denied())?);
    let p = policy(s).await?;
    let ua = h
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if ua.len() > 1024 {
        *reason = "ua_length".into();
        return Err(denied());
    }
    if p.config.probe_protection {
        let mut counters = s.subscription_access.counters.lock().unwrap();
        let now = Instant::now();
        if counters.len() >= 8192 {
            let mut prune = s.subscription_access.prune.lock().unwrap();
            if prune.elapsed() >= Duration::from_secs(1) {
                counters.retain(|_, v| v.start.elapsed() < Duration::from_secs(60));
                *prune = now;
            }
        }
        if !counters.contains_key(&ip) && counters.len() >= 8192 {
            *reason = "capacity".into();
            return Err(denied());
        }
        let value = counters.entry(ip).or_insert(Counter {
            start: now,
            requests: 0,
            failed: 0,
        });
        if value.start.elapsed() >= Duration::from_secs(60) {
            *value = Counter {
                start: now,
                requests: 0,
                failed: 0,
            };
        }
        value.requests = value.requests.saturating_add(1);
        if value.requests > p.config.per_ip_minute || value.failed >= p.config.failed_per_ip_minute
        {
            *reason = "probe_rate".into();
            return Err(denied());
        }
    }
    if let Some(why) = p.rejects(ip, ua, p.country(ip).as_deref()) {
        *reason = why.into();
        failure(s, ip);
        return Err(denied());
    }
    Ok(Guard {
        ip,
        _permit: permit,
    })
}
pub fn failure(s: &App, ip: IpAddr) {
    if let Some(v) = s.subscription_access.counters.lock().unwrap().get_mut(&ip) {
        v.failed = v.failed.saturating_add(1);
    }
}
pub fn unavailable() -> Error {
    denied()
}
pub async fn settings(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let r=sqlx::query("SELECT config,version,geo_data IS NOT NULL AS geo_ready,geo_updated_at,geo_source,octet_length(geo_data) AS geo_bytes FROM subscription_access").fetch_one(&s.db).await?;
    let c: Config = serde_json::from_value(r.get("config")).map_err(|_| bad("配置无法读取"))?;
    Ok(Json(
        json!({"config":c,"version":r.get::<i64,_>("version"),"geo_ready":r.get::<bool,_>("geo_ready"),"geo_updated_at":r.get::<Option<chrono::DateTime<Utc>>,_>("geo_updated_at"),"geo_source":r.get::<String,_>("geo_source"),"geo_bytes":r.get::<Option<i32>,_>("geo_bytes")}),
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Save {
    config: Config,
    version: i64,
}
pub async fn save(State(s): State<App>, h: HeaderMap, Json(mut b): Json<Save>) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    validate(&mut b.config)?;
    let mut tx = s.db.begin().await?;
    let r = sqlx::query(
        "SELECT version,geo_data IS NOT NULL AS ready FROM subscription_access FOR UPDATE",
    )
    .fetch_one(&mut *tx)
    .await?;
    if r.get::<i64, _>("version") != b.version {
        return Err(bad("配置已变化，请刷新后重试"));
    }
    if (!b.config.country_allow.is_empty() || !b.config.country_deny.is_empty())
        && !r.get::<bool, _>("ready")
    {
        return Err(bad("请先下载地区数据库"));
    }
    sqlx::query("UPDATE subscription_access SET config=$1,version=version+1")
        .bind(json!(b.config))
        .execute(&mut *tx)
        .await?;
    auth::event(
        &mut tx,
        Some(a.user.id),
        "site.subscription_access",
        None,
        "",
    )
    .await?;
    tx.commit().await?;
    *s.subscription_access.policy.lock().await = None;
    Ok(Json(json!({"ok":true})))
}
pub(crate) const MAX_DB: usize = 128 * 1024 * 1024;
pub(crate) async fn install(s: &App, uid: i64, data: Vec<u8>, source: &str) -> Api<()> {
    install_databases(s, uid, data, source, None).await
}
pub(crate) async fn install_databases(
    s: &App,
    uid: i64,
    data: Vec<u8>,
    source: &str,
    asn: Option<Vec<u8>>,
) -> Api<()> {
    if data.len() > MAX_DB {
        return Err(bad("地区数据库不能超过 128 MiB"));
    }
    let reader =
        Reader::from_source(data.as_slice()).map_err(|_| bad("不是有效的 MMDB 地区数据库"))?;
    let kind = &reader.metadata.database_type;
    if !kind.contains("Country") && !kind.contains("City") && !kind.contains("country") {
        return Err(bad("请使用 Country 或 City 地区数据库"));
    }
    let build_epoch =
        i64::try_from(reader.metadata.build_epoch).map_err(|_| bad("数据库日期无效"))?;
    drop(reader);
    let asn_epoch = if let Some(ref data) = asn {
        if data.len() > MAX_DB {
            return Err(bad("ASN 数据库超出容量限制"));
        }
        let reader =
            Reader::from_source(data.as_slice()).map_err(|_| bad("不是有效的 ASN 数据库"))?;
        if reader.metadata.database_type != "GeoLite2-ASN" {
            return Err(bad("ASN 数据库类型不符"));
        }
        Some(i64::try_from(reader.metadata.build_epoch).map_err(|_| bad("ASN 数据库日期无效"))?)
    } else {
        None
    };
    let bytes = data;
    let mut tx = s.db.begin().await?;
    sqlx::query("UPDATE subscription_access SET geo_data=$1,geo_updated_at=now(),geo_source=$2,geo_build_epoch=$3,version=version+1").bind(bytes).bind(source).bind(build_epoch).execute(&mut *tx).await?;
    if let Some(asn) = asn {
        sqlx::query(
            "UPDATE subscription_access SET asn_data=$1,asn_updated_at=now(),asn_build_epoch=$2",
        )
        .bind(asn)
        .bind(asn_epoch)
        .execute(&mut *tx)
        .await?;
    }
    auth::event(&mut tx, Some(uid), "site.subscription_geoip", None, "").await?;
    tx.commit().await?;
    *s.subscription_access.policy.lock().await = None;
    Ok(())
}
pub async fn upload(State(s): State<App>, request: Request) -> Api<Json<Value>> {
    let a = auth::admin(&s, request.headers(), true).await?;
    auth::rate(&s, "geoip-update", &a.user.id.to_string(), 60, 2).await?;
    let _permit = s
        .subscription_access
        .updates
        .clone()
        .try_acquire_owned()
        .map_err(|_| bad("地区数据库正在更新"))?;
    let body = tokio::time::timeout(
        Duration::from_secs(30),
        to_bytes(request.into_body(), MAX_DB),
    )
    .await
    .map_err(|_| bad("上传超时"))?
    .map_err(|_| bad("上传文件超出限制"))?;
    install(&s, a.user.id, body.to_vec(), "管理员上传").await?;
    Ok(Json(json!({"ok":true})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    ip: String,
    ua: String,
}
pub async fn preview(
    State(s): State<App>,
    h: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(b): Json<Preview>,
) -> Api<Json<Value>> {
    auth::admin(&s, &h, true).await?;
    let ip = if b.ip.trim().is_empty() {
        client_ip(&s, &h, peer)
    } else {
        b.ip
    };
    let ip = normalize(ip.parse().map_err(|_| bad("IP 地址无效"))?);
    if b.ua.len() > 1024 {
        return Err(bad("UA 太长"));
    }
    let p = policy(&s).await?;
    let country = p.country(ip);
    Ok(Json(
        json!({"ip":ip,"country":country,"allowed":p.accepts(ip,&b.ua,country.as_deref())}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trusted_ip_identity_and_literal_rules() {
        assert_eq!(
            network("::ffff:192.0.2.1/120").unwrap().to_string(),
            "192.0.2.0/24"
        );
        assert!(network("::ffff:192.0.2.1/80").is_err());
        let mut config = Config {
            ua_allow: vec!["CLIENT".into()],
            ua_deny: vec!["scanner".into()],
            country_allow: vec!["US".into()],
            country_deny: vec!["CN".into()],
            ..Default::default()
        };
        validate(&mut config).unwrap();
        let p = Policy {
            config,
            version: 0,
            geo: None,
            asn: None,
            allow: vec![network("2001:db8::/32").unwrap()],
            deny: vec![network("2001:db8::1").unwrap()],
        };
        let ip = "2001:db8::2".parse().unwrap();
        assert!(p.accepts(ip, "Client/1", Some("US")));
        assert!(!p.accepts(ip, "Client/1", None));
        assert!(!p.accepts(ip, "Client scanner", Some("US")));
        assert!(!p.accepts("2001:db8::1".parse().unwrap(), "Client/1", Some("US")));
        assert!(!p.accepts(ip, "Client/1", Some("CN")));
        assert!(!p.accepts("2001:db9::2".parse().unwrap(), "Client/1", Some("US")));
    }
}
