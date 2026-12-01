//! Controller-owned DNS-01 certificate issuance. Provider credentials never leave the controller.
use crate::{Api, App, bad, builtin_doh, doh_admin, secrets};
use chrono::{DateTime, Utc};
use instant_acme::{
    Account, AuthorizationStatus, ChallengeType, Identifier, LetsEncrypt, NewAccount, NewOrder,
    OrderStatus, RetryPolicy,
};
use serde_json::json;
use sqlx::Row;
use std::{
    io::Write,
    process::{Command, Stdio},
    time::Duration,
};
fn expires(cert: &str) -> anyhow::Result<DateTime<Utc>> {
    let mut p = Command::new("openssl")
        .args(["x509", "-noout", "-enddate"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    p.stdin.take().unwrap().write_all(cert.as_bytes())?;
    let out = p.wait_with_output()?;
    anyhow::ensure!(out.status.success(), "invalid certificate");
    let text = String::from_utf8(out.stdout)?;
    let time = text
        .trim()
        .strip_prefix("notAfter=")
        .ok_or_else(|| anyhow::anyhow!("invalid expiry"))?;
    Ok(chrono::NaiveDateTime::parse_from_str(time, "%b %e %H:%M:%S %Y GMT")?.and_utc())
}
pub async fn ensure(s: &App) -> Api<()> {
    let c = builtin_doh::config(s).await?;
    let domain = builtin_doh::fqdn(&c.hostname, &c.zone_name)?;
    let row=sqlx::query("SELECT certificate,private_key,cert_domain,cert_expires_at,cert_retry_at,acme_credentials FROM doh_deployment").fetch_one(&s.db).await?;
    if row.get::<String, _>("cert_domain") == domain
        && !row.get::<String, _>("certificate").is_empty()
    {
        let cert = secrets::open(s, row.get("certificate"))?;
        let key = secrets::open(s, row.get("private_key"))?;
        let host = domain.clone();
        let valid = tokio::task::spawn_blocking(move || {
            crate::certificates::validate(&cert, &key, &host)?;
            expires(&cert)
        })
        .await
        .map_err(|_| bad("证书检查失败"))?;
        if let Ok(actual) = valid {
            let known: Option<DateTime<Utc>> = row.get("cert_expires_at");
            let expiry = known.unwrap_or(actual);
            if known.is_none() {
                sqlx::query("UPDATE doh_deployment SET cert_expires_at=$1 WHERE singleton")
                    .bind(actual)
                    .execute(&s.db)
                    .await?;
            }
            if expiry > Utc::now() + chrono::Duration::days(30) {
                return Ok(());
            }
        }
    }
    // Integration fixtures must never register accounts or request real certificates.
    if builtin_doh::api_base(s).starts_with("http://127.0.0.1:") {
        return Err(bad("隔离测试需预置测试证书"));
    }
    if row
        .get::<Option<DateTime<Utc>>, _>("cert_retry_at")
        .is_some_and(|v| v > Utc::now())
    {
        return Err(bad(
            "证书申请暂未完成，已安排延后重试，请检查 DNS Edit 权限及证书机构限制",
        ));
    }
    sqlx::query("UPDATE doh_deployment SET cert_retry_at=now()+interval '1 hour' WHERE singleton")
        .execute(&s.db)
        .await?;
    cleanup(s, &c).await?;
    let result = tokio::time::timeout(
        Duration::from_secs(480),
        issue(s, &c, &domain, row.get("acme_credentials")),
    )
    .await
    .map_err(|_| bad("证书申请超时，将延后重试"));
    let cleaned = cleanup(s, &c).await;
    let (cert, key) = result??;
    let cc = cert.clone();
    let kk = key.clone();
    let host = domain.clone();
    let expiry = tokio::task::spawn_blocking(move || {
        crate::certificates::validate(&cc, &kk, &host)?;
        expires(&cc)
    })
    .await
    .map_err(|_| bad("证书检查失败"))?
    .map_err(|_| bad("证书机构返回的证书无效"))?;
    let cert = secrets::seal(s, &cert)?;
    let key = secrets::seal(s, &key)?;
    if sqlx::query("UPDATE doh_deployment d SET certificate=$1,private_key=$2,cert_domain=$3,domain=$3,cert_expires_at=$4,cert_retry_at=NULL,version=d.version+1 FROM builtin_doh_settings b WHERE b.zone_id=$5 AND b.hostname=$6").bind(cert).bind(key).bind(domain).bind(expiry).bind(&c.zone_id).bind(&c.hostname).execute(&s.db).await?.rows_affected()!=1{return Err(bad("申请期间域名已变化，请重新保存解析服务器"))}
    cleaned?;
    Ok(())
}
async fn issue(
    s: &App,
    c: &builtin_doh::Config,
    domain: &str,
    stored: String,
) -> Api<(String, String)> {
    let builder = Account::builder().map_err(|_| bad("无法初始化 ACME 客户端"))?;
    let account = if stored.is_empty() {
        let (a, credentials) = builder
            .create(
                &NewAccount {
                    contact: &[],
                    terms_of_service_agreed: true,
                    only_return_existing: false,
                },
                LetsEncrypt::Production.url().to_owned(),
                None,
            )
            .await
            .map_err(|_| bad("无法注册证书账户，请检查网络或稍后重试"))?;
        let value = serde_json::to_string(&credentials).map_err(|_| bad("证书账户保存失败"))?;
        sqlx::query("UPDATE doh_deployment SET acme_credentials=$1 WHERE singleton")
            .bind(secrets::seal(s, &value)?)
            .execute(&s.db)
            .await?;
        a
    } else {
        let value = secrets::open(s, &stored)?;
        let credentials = serde_json::from_str(&value).map_err(|_| bad("证书账户数据无效"))?;
        builder
            .from_credentials(credentials)
            .await
            .map_err(|_| bad("无法连接证书账户"))?
    };
    let identifiers = [Identifier::Dns(domain.to_owned())];
    let mut order = account
        .new_order(&NewOrder::new(&identifiers))
        .await
        .map_err(|_| bad("证书订单创建失败，请检查域名或签发频率限制"))?;
    let mut auths = order.authorizations();
    while let Some(auth) = auths.next().await {
        let mut auth = auth.map_err(|_| bad("证书授权查询失败"))?;
        if auth.status == AuthorizationStatus::Valid {
            continue;
        }
        if auth.status != AuthorizationStatus::Pending {
            return Err(bad("证书授权状态无效"));
        }
        let mut challenge = auth
            .challenge(ChallengeType::Dns01)
            .ok_or_else(|| bad("证书机构未提供 DNS 验证"))?;
        if challenge.identifier().to_string() != domain {
            return Err(bad("证书验证域名不匹配"));
        }
        let name = format!("_acme-challenge.{domain}");
        let value = challenge.key_authorization().dns_value();
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO doh_acme_challenges(zone_id,name,value) VALUES($1,$2,$3) RETURNING id",
        )
        .bind(&c.zone_id)
        .bind(&name)
        .bind(&value)
        .fetch_one(&s.db)
        .await?;
        let marker = challenge_marker(s).await?;
        doh_admin::cf(
            s,
            c,
            reqwest::Method::POST,
            &format!("/zones/{}/dns_records", c.zone_id),
            Some(json!({"type":"TXT","name":name,"content":value,"ttl":60,"comment":marker})),
        )
        .await?;
        wait_txt(&name, &value).await?;
        challenge
            .set_ready()
            .await
            .map_err(|_| bad("DNS 验证未通过，请检查 DNS 权限或域名 CAA 设置"))?;
        let _ = id; // Durable cleanup intent also covers lost provider responses and restarts.
    }
    if order
        .poll_ready(&RetryPolicy::default())
        .await
        .map_err(|_| bad("证书 DNS 验证失败，请检查 DNS 或 CAA 设置"))?
        != OrderStatus::Ready
    {
        return Err(bad("证书尚未完成验证"));
    }
    let key = order.finalize().await.map_err(|_| bad("证书签发失败"))?;
    let cert = order
        .poll_certificate(&RetryPolicy::default())
        .await
        .map_err(|_| bad("下载证书失败"))?;
    Ok((cert, key))
}
fn verification_query(name: &str) -> Api<hickory_proto::op::Message> {
    use hickory_proto::{
        op::{Message, Query},
        rr::{Name, RecordType},
    };
    let mut q = Message::query();
    q.queries.push(Query::query(
        Name::from_utf8(format!("{}.", name.trim_end_matches('.')))
            .map_err(|_| bad("验证域名无效"))?,
        RecordType::TXT,
    ));
    Ok(q)
}
async fn wait_txt(name: &str, value: &str) -> Api<()> {
    use hickory_proto::{op::Message, rr::RData};
    let q = verification_query(name)?;
    let client = astriva_doh::resolver::client().map_err(|_| bad("DNS 验证连接失败"))?;
    for _ in 0..60 {
        if let Ok(raw) = astriva_doh::resolver::public(&client, &q).await {
            if let Ok(reply) = Message::from_vec(&raw) {
                if reply.answers.iter().any(|a|matches!(&a.data,RData::TXT(t) if t.txt_data.iter().flat_map(|b|b.iter().copied()).collect::<Vec<_>>()==value.as_bytes())){return Ok(())}
            }
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
    Err(bad("DNS 验证记录尚未传播，将延后重试"))
}
async fn challenge_marker(s: &App) -> Api<String> {
    let id: uuid::Uuid = sqlx::query_scalar("SELECT instance_id FROM builtin_doh_settings")
        .fetch_one(&s.db)
        .await?;
    Ok(format!("Astriva DoH ACME {id}"))
}
pub async fn cleanup(s: &App, c: &builtin_doh::Config) -> Api<()> {
    let marker = challenge_marker(s).await?;
    let rows =
        sqlx::query("SELECT id,zone_id,name,value FROM doh_acme_challenges ORDER BY id LIMIT 100")
            .fetch_all(&s.db)
            .await?;
    for row in rows {
        let zone: String = row.get("zone_id");
        let name: String = row.get("name");
        let value: String = row.get("value");
        let records = doh_admin::cf(
            s,
            c,
            reqwest::Method::GET,
            &format!("/zones/{zone}/dns_records?type=TXT&name={name}&per_page=100"),
            None,
        )
        .await?;
        let records = records
            .as_array()
            .ok_or_else(|| bad("证书验证记录响应无效"))?;
        if records.len() >= 100 {
            return Err(bad("证书验证记录过多，请检查 DNS"));
        }
        for r in records {
            if r["comment"].as_str() == Some(&marker) && r["content"].as_str() == Some(&value) {
                let id = r["id"]
                    .as_str()
                    .filter(|v| v.len() == 32 && v.bytes().all(|b| b.is_ascii_hexdigit()))
                    .ok_or_else(|| bad("证书验证记录 ID 无效"))?;
                doh_admin::cf(
                    s,
                    c,
                    reqwest::Method::DELETE,
                    &format!("/zones/{zone}/dns_records/{id}"),
                    None,
                )
                .await?;
            }
        }
        sqlx::query("DELETE FROM doh_acme_challenges WHERE id=$1")
            .bind(row.get::<i64, _>("id"))
            .execute(&s.db)
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn dns_challenge_question_matches_wire_response() {
        for name in [
            "_acme-challenge.doh.example.com",
            "_acme-challenge.doh.example.com.",
        ] {
            let q = super::verification_query(name).unwrap();
            assert_eq!(
                q.queries,
                hickory_proto::op::Message::from_vec(&q.to_vec().unwrap())
                    .unwrap()
                    .queries
            );
        }
    }
}
