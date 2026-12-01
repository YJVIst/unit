use crate::{Api, App, auth, bad, network, secrets};
use axum::{
    Json,
    body::{Body, Bytes},
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
fn client() -> Api<reqwest::Client> {
    reqwest::Client::builder()
        .unix_socket(
            std::env::var("ASTRIVA_MAINTENANCE_SOCKET")
                .unwrap_or_else(|_| "/run/astriva-maintenance/control.sock".into()),
        )
        .timeout(Duration::from_secs(3600))
        .connect_timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| bad("维护服务连接失败"))
}
pub(crate) async fn request(
    method: reqwest::Method,
    path: &str,
    body: Option<Value>,
) -> Api<Value> {
    let mut req = client()?.request(method, format!("http://localhost{path}"));
    if let Some(b) = body {
        req = req.json(&b);
    }
    let response = req
        .send()
        .await
        .map_err(|_| bad("独立维护服务尚未就绪，请按维护部署说明启用服务"))?;
    let status = response.status();
    let v = response
        .json::<Value>()
        .await
        .map_err(|_| bad("维护服务响应无效"))?;
    if !status.is_success() {
        return Err(bad(v["error"].as_str().unwrap_or("维护操作失败")));
    }
    Ok(v)
}
fn id(v: &str) -> Api<()> {
    if v.len() != 32
        || !v
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(bad("编号无效"));
    }
    Ok(())
}
pub(crate) async fn reauth(s: &App, h: &HeaderMap, password: String) -> Api<i64> {
    let a = auth::admin(s, h, true).await?;
    auth::rate(s, "maintenance-reauth", &a.user.id.to_string(), 300, 5).await?;
    if password.len() > 128 || !auth::verify(password, a.user.password_hash).await {
        return Err(bad("管理员密码错误"));
    }
    Ok(a.user.id)
}
pub async fn status(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    match request(reqwest::Method::GET, "/status", None).await {
        Ok(v) => Ok(Json(v)),
        Err(_) => Ok(Json(
            json!({"ready":false,"current":env!("CARGO_PKG_VERSION"),"timezone":"Asia/Hong_Kong","message":"维护服务尚未启用。新安装由安装器自动配置；已有源码或二进制部署需先按维护部署说明绑定服务、环境文件与程序路径。","jobs":[],"backups":[]}),
        )),
    }
}
pub async fn check(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    auth::rate(&s, "maintenance-check", &a.user.id.to_string(), 60, 5).await?;
    Ok(Json(
        request(reqwest::Method::POST, "/check", Some(json!({}))).await?,
    ))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeRelease {
    #[serde(default)]
    version: String,
    arch: String,
}
pub async fn agent_release(
    State(mut s): State<App>, h: HeaderMap, Json(b): Json<NodeRelease>,
) -> Api<impl IntoResponse> {
    s.db = s.agent_db.clone();
    let id = network::agent_identity(&s, &h).await?;
    auth::rate(&s, "node-private-release", &id.to_string(), 60, 10).await?;
    if b.version.len() > 32 || !["amd64", "arm64"].contains(&b.arch.as_str()) {
        return Err(bad("节点发布参数无效"));
    }
    let v = request(reqwest::Method::POST, "/node-release", Some(json!({"version":b.version,"arch":b.arch}))).await?;
    Ok(([("cache-control", "no-store"), ("referrer-policy", "no-referrer")], Json(v)))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    kind: String,
    password: String,
    #[serde(default)]
    backup_password: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    upload_id: String,
    confirmation: String,
}
pub async fn start(State(s): State<App>, h: HeaderMap, Json(b): Json<Action>) -> Api<Json<Value>> {
    let uid = reauth(&s, &h, b.password).await?;
    if !["backup", "restore", "update"].contains(&b.kind.as_str())
        || b.confirmation
            != match b.kind.as_str() {
                "restore" => "RESTORE",
                "update" => "UPDATE",
                _ => "BACKUP",
            }
    {
        return Err(bad("请确认操作"));
    }
    if b.kind == "restore" {
        id(&b.upload_id)?;
    }
    let mut tx = s.db.begin().await?;
    auth::event(
        &mut tx,
        Some(uid),
        &format!("maintenance.{}", b.kind),
        None,
        "",
    )
    .await?;
    tx.commit().await?;
    let token = auth::random_token();
    let mut v=request(reqwest::Method::POST,"/jobs",Some(json!({"kind":b.kind,"backup_password":b.backup_password,"version":b.version,"upload_id":b.upload_id,"monitor_hash":hex::encode(secrets::digest(&token))}))).await?;
    v["monitor_key"] = json!(token);
    Ok(Json(v))
}
pub async fn progress(Path(job): Path<String>, h: HeaderMap) -> Api<Json<Value>> {
    id(&job)?;
    let key = h
        .get("x-maintenance-key")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if key.len() != 64 {
        return Err(crate::unauthorized());
    }
    let mut j = request(reqwest::Method::GET, &format!("/jobs/{job}"), None).await?;
    if j["monitor_hash"].as_str() != Some(&hex::encode(secrets::digest(key))) {
        return Err(crate::unauthorized());
    }
    if let Some(o) = j.as_object_mut() {
        for k in [
            "monitor_hash",
            "mutating",
            "stopped",
            "verified",
            "rollback_ready",
        ] {
            o.remove(k);
        }
    }
    Ok(Json(j))
}
pub async fn upload(State(s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    let a = auth::admin(&s, &h, true).await?;
    auth::rate(&s, "maintenance-upload", &a.user.id.to_string(), 3600, 10).await?;
    Ok(Json(
        request(reqwest::Method::POST, "/upload", Some(json!({}))).await?,
    ))
}
pub async fn chunk(
    State(s): State<App>,
    h: HeaderMap,
    Path((file, offset)): Path<(String, u64)>,
    body: Bytes,
) -> Api<Json<Value>> {
    auth::admin(&s, &h, true).await?;
    id(&file)?;
    if body.is_empty() || body.len() > 262144 || offset > 2 * 1024 * 1024 * 1024 {
        return Err(bad("上传分块无效"));
    }
    let r = client()?
        .put(format!("http://localhost/upload/{file}/{offset}"))
        .body(body)
        .send()
        .await
        .map_err(|_| bad("上传失败，可重试当前分块"))?;
    let status = r.status();
    let v: Value = r.json().await.map_err(|_| bad("上传响应无效"))?;
    if !status.is_success() {
        return Err(bad(v["error"].as_str().unwrap_or("上传失败")));
    }
    Ok(Json(v))
}
pub async fn download(
    State(s): State<App>,
    h: HeaderMap,
    Path(file): Path<String>,
) -> Api<Response> {
    auth::admin(&s, &h, false).await?;
    id(&file)?;
    let r = client()?
        .get(format!("http://localhost/download/{file}"))
        .send()
        .await
        .map_err(|_| bad("备份下载失败"))?;
    if !r.status().is_success() {
        return Err(bad("备份不存在或已删除"));
    }
    let len = r.content_length();
    let mut response = Body::from_stream(r.bytes_stream()).into_response();
    response
        .headers_mut()
        .insert("content-type", "application/octet-stream".parse().unwrap());
    response.headers_mut().insert(
        "content-disposition",
        format!("attachment; filename=\"astriva-{file}.yjb\"")
            .parse()
            .unwrap(),
    );
    response
        .headers_mut()
        .insert("cache-control", "no-store".parse().unwrap());
    if let Some(n) = len {
        response
            .headers_mut()
            .insert("content-length", n.to_string().parse().unwrap());
    }
    Ok(response)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Password {
    password: String,
}
pub async fn delete_backup(
    State(s): State<App>,
    h: HeaderMap,
    Path(file): Path<String>,
    Json(b): Json<Password>,
) -> Api<Json<Value>> {
    reauth(&s, &h, b.password).await?;
    id(&file)?;
    Ok(Json(
        request(reqwest::Method::DELETE, &format!("/download/{file}"), None).await?,
    ))
}
pub async fn delete_upload(
    State(s): State<App>,
    h: HeaderMap,
    Path(file): Path<String>,
) -> Api<Json<Value>> {
    auth::admin(&s, &h, true).await?;
    id(&file)?;
    Ok(Json(
        request(reqwest::Method::DELETE, &format!("/upload/{file}"), None).await?,
    ))
}
pub async fn agent_poll(State(mut s): State<App>, h: HeaderMap) -> Api<Json<Value>> {
    s.db = s.agent_db.clone();
    let id = network::agent_identity(&s, &h).await?;
    let v = h
        .get("x-astriva-updater-version").or_else(|| h.get("x-yjunit-updater-version"))
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let arch = h
        .get("x-astriva-arch").or_else(|| h.get("x-yjunit-arch"))
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if v.len() > 32
        || v.split('.').count() != 3
        || v.split('.').any(|v| v.parse::<u32>().is_err())
        || !["amd64", "arm64"].contains(&arch)
    {
        return Err(bad("更新服务版本信息无效"));
    }
    sqlx::query(
        "UPDATE servers SET updater_version=$1,updater_arch=$2,updater_seen=now(),updater_features=$4 WHERE id=$3 AND token_hash=$5 AND NOT deleted AND enabled",
    )
    .bind(v)
    .bind(arch)
    .bind(id)
    .bind(h.get("x-astriva-features").or_else(|| h.get("x-yjunit-features")).and_then(|v|v.to_str().ok()).unwrap_or("").split(',').filter(|v|["retirement-v1","node-repository-v1"].contains(v)).take(2).collect::<Vec<_>>().join(","))
    .bind(network::agent_token_hash(&h)?)
    .execute(&s.db)
    .await?;
    let job = crate::server_updates::claim(&s.db, id, &network::agent_token_hash(&h)?).await?;
    let health:Value=sqlx::query_scalar("SELECT jsonb_build_object('healthy',last_seen>now()-interval '15 seconds' AND last_error='' AND applied_revision=desired_revision AND (running OR NOT EXISTS(SELECT 1 FROM nodes WHERE server_id=$1 AND enabled AND NOT deleted)), 'agent_version',agent_version,'core_version',core_version,'xray_version',xray_version) FROM servers WHERE id=$1").bind(id).fetch_one(&s.db).await?;
    Ok(Json(json!({"job":job,"health":health})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    state: String,
    message: String,
}
pub async fn agent_report(
    State(mut s): State<App>,
    h: HeaderMap,
    Path(id): Path<uuid::Uuid>,
    Json(b): Json<Report>,
) -> Api<Json<Value>> {
    s.db = s.agent_db.clone();
    let server = network::agent_identity(&s, &h).await?;
    if !["running", "succeeded", "failed"].contains(&b.state.as_str()) || b.message.len() > 1000 {
        return Err(bad("更新报告无效"));
    }
    let n=sqlx::query("UPDATE server_updates SET state=$1,message=$2,updated_at=now() WHERE id=$3 AND server_id=$4 AND (state IN('pending','running') OR state=$1)").bind(b.state).bind(b.message).bind(id).bind(server).execute(&s.db).await?.rows_affected();
    if n == 0 {
        return Err(crate::Error(
            StatusCode::NOT_FOUND,
            "更新任务不存在或已完成".into(),
        ));
    }
    Ok(Json(json!({"ok":true})))
}

pub async fn server_jobs(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<i64>,
) -> Api<Json<Value>> {
    auth::admin(&s, &h, false).await?;
    let items:Vec<Value>=sqlx::query_scalar("SELECT to_jsonb(j) FROM server_updates j WHERE server_id=$1 ORDER BY created_at DESC LIMIT 10").bind(id).fetch_all(&s.db).await?;
    Ok(Json(json!({"items":items})))
}
