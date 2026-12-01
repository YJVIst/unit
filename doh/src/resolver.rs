use crate::{Snapshot, firewall, logging::Attempt};
use anyhow::{Result, bail};
use hickory_proto::{
    op::{Edns, Message, MessageType, OpCode, ResponseCode},
    rr::{
        DNSClass, Name, RData, Record, RecordType,
        rdata::{A, AAAA, SOA},
    },
};
use std::{
    net::IpAddr,
    sync::Arc,
    time::{Duration, Instant},
};

pub struct Live {
    pub snapshot: Arc<Snapshot>,
    pub policy: Arc<firewall::Policy>,
    pub geo: Option<Arc<maxminddb::Reader<Vec<u8>>>>,
    pub asn: Option<Arc<maxminddb::Reader<Vec<u8>>>>,
    pub deadline: Instant,
    pub received: Instant,
    pub server_time: i64,
}
impl Live {
    pub fn current_time(&self) -> i64 {
        self.server_time
            .saturating_add(self.received.elapsed().as_secs() as i64)
    }
    pub fn available(&self) -> bool {
        self.snapshot.enabled && Instant::now() < self.deadline
    }
    pub fn authorize<'a>(&'a self, token: &str, event: &mut Attempt) -> Option<&'a crate::User> {
        if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let hash = crate::digest(token.as_bytes());
        let user = self.snapshot.users.get(&hash)?;
        event.user_id = user.id;
        event.user_name = user.name.clone();
        event.email = user.email.clone();
        event.generation = hash;
        (self.available() && user.expires_at > self.current_time()).then_some(user)
    }
    pub fn firewall(&self, ip: IpAddr, ua: &str) -> Result<Option<&'static str>> {
        let c = &self.policy.config;
        if !c.enabled {
            return Ok(None);
        }
        let country = if firewall::needs_geo(c) {
            let geo = self
                .geo
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("geo unavailable"))?;
            geo.lookup::<maxminddb::geoip2::Country>(ip)
                .ok()
                .flatten()
                .and_then(|v| v.country.and_then(|c| c.iso_code))
                .map(str::to_owned)
        } else {
            None
        };
        let asn = if firewall::needs_asn(c) {
            let geo = self
                .asn
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("asn unavailable"))?;
            geo.lookup::<maxminddb::geoip2::Asn>(ip)
                .ok()
                .flatten()
                .and_then(|v| v.autonomous_system_number)
        } else {
            None
        };
        Ok(firewall::reason(
            &self.policy,
            ip,
            ua,
            country.as_deref(),
            asn,
        ))
    }
}
pub fn parse(bytes: &[u8]) -> Result<Message> {
    if !(12..=4096).contains(&bytes.len()) {
        bail!("invalid DNS length")
    }
    let q = Message::from_vec(bytes)?;
    if q.metadata.message_type != MessageType::Query
        || q.queries.len() != 1
        || !q.answers.is_empty()
        || !q.authorities.is_empty()
        || !q.additionals.is_empty()
    {
        bail!("invalid DNS query")
    }
    Ok(q)
}
/// None means a public name. Private zones and all known node names never leave the worker.
pub fn private(s: &Snapshot, plan: i64, q: &Message) -> Result<Option<Vec<u8>>> {
    let question = &q.queries[0];
    let name = question
        .name()
        .to_ascii()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let mut reply = Message::response(q.metadata.id, q.metadata.op_code);
    reply.metadata.recursion_desired = q.metadata.recursion_desired;
    reply.metadata.recursion_available = true;
    reply.queries = q.queries.clone();
    if let Some(edns) = &q.edns {
        let mut e = Edns::new();
        e.set_version(0).set_max_payload(1232);
        reply.edns = Some(e);
        if edns.version() != 0 {
            reply.metadata.response_code = ResponseCode::BADVERS;
            return Ok(Some(reply.to_vec()?));
        }
    }
    if q.metadata.op_code != OpCode::Query {
        reply.metadata.response_code = ResponseCode::NotImp;
        return Ok(Some(reply.to_vec()?));
    }
    if question.query_class() != DNSClass::IN
        || matches!(
            question.query_type(),
            RecordType::AXFR | RecordType::IXFR | RecordType::ANY
        )
    {
        reply.metadata.response_code = ResponseCode::Refused;
        return Ok(Some(reply.to_vec()?));
    }
    let zone = name.split('.').enumerate().find_map(|(i, _)| {
        let z = name.split('.').skip(i).collect::<Vec<_>>().join(".");
        s.zones.get(&z).map(|v| (z, *v))
    });
    if let Some((zone, enabled)) = zone {
        reply.metadata.authoritative = true;
        let allowed = enabled && s.nodes.get(&name).is_some_and(|v| v.contains(&plan));
        let records = if allowed {
            s.records.get(&name).map(Vec::as_slice).unwrap_or(&[])
        } else {
            &[]
        };
        let records: Vec<_> = records.iter().filter(|r| r.zone == zone).collect();
        if records.len() > 64 {
            bail!("too many records")
        }
        if records.is_empty() {
            reply.metadata.response_code = ResponseCode::NXDomain
        }
        let ttl = records
            .iter()
            .filter(|r| r.kind == question.query_type().to_string())
            .map(|r| r.ttl)
            .min()
            .unwrap_or(60);
        for r in records {
            let data = match (question.query_type(), r.kind.as_str()) {
                (RecordType::A, "A") => r.value.parse().ok().map(|v| RData::A(A(v))),
                (RecordType::AAAA, "AAAA") => r.value.parse().ok().map(|v| RData::AAAA(AAAA(v))),
                _ => None,
            };
            if let Some(data) = data {
                reply
                    .answers
                    .push(Record::from_rdata(question.name().clone(), ttl, data));
            }
        }
        if reply.answers.is_empty() {
            let origin = Name::from_utf8(&zone)?;
            let soa = SOA::new(
                origin.clone(),
                Name::from_utf8(format!("hostmaster.{zone}"))?,
                1,
                60,
                30,
                3600,
                15,
            );
            reply
                .authorities
                .push(Record::from_rdata(origin, 15, RData::SOA(soa)));
        }
        return Ok(Some(reply.to_vec()?));
    }
    if s.nodes.contains_key(&name) {
        reply.metadata.response_code = ResponseCode::NXDomain;
        return Ok(Some(reply.to_vec()?));
    }
    Ok(None)
}
pub async fn public(client: &reqwest::Client, q: &Message) -> Result<Vec<u8>> {
    let mut clean = Message::query();
    clean.metadata.id = q.metadata.id;
    clean.metadata.recursion_desired = true;
    clean.queries = q.queries.clone();
    let mut r = client
        .post("https://1.1.1.1/dns-query")
        .header("content-type", "application/dns-message")
        .header("accept", "application/dns-message")
        .body(clean.to_vec()?)
        .send()
        .await?;
    if !r.status().is_success()
        || !r
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.split(';').next() == Some("application/dns-message"))
    {
        bail!("upstream unavailable")
    }
    let mut bytes = vec![];
    while let Some(b) = r.chunk().await? {
        if bytes.len() + b.len() > 65535 {
            bail!("oversized upstream response")
        }
        bytes.extend_from_slice(&b)
    }
    let response = Message::from_vec(&bytes)?;
    if response.metadata.message_type != MessageType::Response
        || response.metadata.id != q.metadata.id
        || response.queries != q.queries
        || response.metadata.op_code != OpCode::Query
    {
        bail!("invalid upstream response")
    }
    Ok(bytes)
}
pub fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(3))
        .pool_max_idle_per_host(8)
        .build()?)
}
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub fn fixture() -> Snapshot {
        let token = "a".repeat(64);
        let mut s = Snapshot {
            epoch: "epoch".into(),
            revision: "r1".into(),
            enabled: true,
            domain: "doh.example.test".into(),
            proxied: false,
            certificate: String::new(),
            private_key: String::new(),
            probe_secret: "p".repeat(64),
            firewall_version: 1,
            firewall: Default::default(),
            geo_hash: String::new(),
            asn_hash: String::new(),
            users: Default::default(),
            zones: Default::default(),
            nodes: Default::default(),
            records: Default::default(),
        };
        s.users.insert(
            crate::digest(token.as_bytes()),
            crate::User {
                id: 1,
                name: "test".into(),
                email: "test@example.test".into(),
                plan_id: 7,
                expires_at: 2000,
            },
        );
        s.zones.insert("nodes.example.test".into(), true);
        s.nodes.insert("one.nodes.example.test".into(), vec![7]);
        s.nodes.insert("unconfigured.example.test".into(), vec![]);
        s.records.insert(
            "one.nodes.example.test".into(),
            vec![
                crate::Record {
                    zone: "nodes.example.test".into(),
                    kind: "A".into(),
                    value: "192.0.2.1".into(),
                    ttl: 60,
                },
                crate::Record {
                    zone: "nodes.example.test".into(),
                    kind: "AAAA".into(),
                    value: "2001:db8::1".into(),
                    ttl: 60,
                },
            ],
        );
        s
    }
    pub fn live(s: Snapshot) -> Live {
        Live {
            policy: Arc::new(firewall::compile(s.firewall.clone(), 1).unwrap()),
            snapshot: Arc::new(s),
            geo: None,
            asn: None,
            deadline: Instant::now() + Duration::from_secs(30),
            received: Instant::now(),
            server_time: 1000,
        }
    }
    fn question(name: &str, kind: RecordType) -> Message {
        let mut q = Message::query();
        q.queries.push(hickory_proto::op::Query::query(
            Name::from_utf8(name).unwrap(),
            kind,
        ));
        q
    }
    #[test]
    fn private_zone_and_plan_isolation() {
        let mut s = fixture();
        for kind in [RecordType::A, RecordType::AAAA] {
            let q = question("one.nodes.example.test", kind);
            let bytes = private(&s, 7, &q).unwrap().unwrap();
            let answer = Message::from_vec(&bytes).unwrap();
            assert_eq!(answer.answers.len(), 1);
            assert_eq!(answer.answers[0].record_type(), kind);
            assert_eq!(
                Message::from_vec(&private(&s, 8, &q).unwrap().unwrap())
                    .unwrap()
                    .metadata
                    .response_code,
                ResponseCode::NXDomain
            );
        }
        for name in ["missing.nodes.example.test", "unconfigured.example.test"] {
            assert_eq!(
                Message::from_vec(
                    &private(&s, 7, &question(name, RecordType::A))
                        .unwrap()
                        .unwrap()
                )
                .unwrap()
                .metadata
                .response_code,
                ResponseCode::NXDomain
            );
        }
        assert!(
            private(&s, 7, &question("example.org", RecordType::A))
                .unwrap()
                .is_none()
        );
        s.zones.insert("nodes.example.test".into(), false);
        assert_eq!(
            Message::from_vec(
                &private(&s, 7, &question("one.nodes.example.test", RecordType::A))
                    .unwrap()
                    .unwrap()
            )
            .unwrap()
            .metadata
            .response_code,
            ResponseCode::NXDomain
        );
    }
    #[test]
    fn independent_lease_and_user_expiry() {
        let mut live = live(fixture());
        let token = "a".repeat(64);
        let mut event = Attempt::default();
        assert!(live.authorize(&token, &mut event).is_some());
        assert_eq!(event.user_id, 1);
        live.server_time = 2000;
        assert!(live.authorize(&token, &mut event).is_none());
        live.server_time = 1000;
        live.deadline = Instant::now();
        assert!(live.authorize(&token, &mut event).is_none());
        let mut s = fixture();
        s.users.clear();
        assert!(self::live(s).authorize(&token, &mut event).is_none());
        let mut s = fixture();
        s.enabled = false;
        assert!(self::live(s).authorize(&token, &mut event).is_none());
    }
    #[test]
    fn malformed_and_bulk_queries_are_refused() {
        assert!(parse(&[0; 12]).is_err());
        assert!(parse(&[0; 4097]).is_err());
        let s = fixture();
        let q = question("one.nodes.example.test", RecordType::ANY);
        assert_eq!(
            Message::from_vec(&private(&s, 7, &q).unwrap().unwrap())
                .unwrap()
                .metadata
                .response_code,
            ResponseCode::Refused
        );
        let mut multi = q.clone();
        multi.queries.push(q.queries[0].clone());
        assert!(parse(&multi.to_vec().unwrap()).is_err());
    }
    #[test]
    fn geography_missing_is_fail_closed_and_literal_firewall_matches() {
        let mut s = fixture();
        s.firewall.enabled = true;
        s.firewall.country_allow = vec!["CN".into()];
        assert!(live(s).firewall("192.0.2.1".parse().unwrap(), "").is_err());
        let mut s = fixture();
        s.firewall.enabled = true;
        s.firewall.ip_deny = vec!["192.0.2.0/24".into()];
        assert_eq!(
            live(s).firewall("192.0.2.1".parse().unwrap(), "").unwrap(),
            Some("ip_deny")
        );
    }
}
