//! Bounded failure accounting, never a positive authorization cache.
//! Only a database-confirmed missing token can bypass the next database read (5 seconds).
use crate::{App, Error, doh_monitor::Attempt};
use axum::{
    extract::{ConnectInfo, FromRequestParts, Path, Request, State},
    http::{Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};
use std::{
    net::{IpAddr, SocketAddr},
    time::Instant,
};

pub use astriva_doh::probe::Runtime;
use astriva_doh::probe::{Failure, Key, Limit};
#[derive(Clone)]
pub struct Enabled;
#[derive(Clone)]
pub struct Observation {
    pub event: Attempt,
    pub outcome: &'static str,
}
fn limited(limit: Limit) -> Response {
    let mut r = Error(
        StatusCode::TOO_MANY_REQUESTS,
        "DoH 请求过于频繁，请稍后重试".into(),
    )
    .into_response();
    r.headers_mut().insert(
        header::RETRY_AFTER,
        limit.seconds.to_string().parse().expect("integer header"),
    );
    r.headers_mut()
        .insert(header::CACHE_CONTROL, "no-store".parse().unwrap());
    r
}
fn record_failure(
    s: &App,
    version: i64,
    key: Key,
    kind: Failure,
    confirmed: bool,
    mut event: Attempt,
    outcome: &str,
    response: Response,
) -> Response {
    if let Some(limit) = s
        .doh
        .probe
        .failure(version, key, kind, confirmed, Instant::now())
    {
        event.blocked_by = limit.reason.into();
        s.doh.monitor.record(event, "rate_limited");
        limited(limit)
    } else {
        s.doh.monitor.record(event, outcome);
        response
    }
}

pub async fn protect(State(s): State<App>, request: Request, next: Next) -> Response {
    let (version, enabled) = match crate::doh_firewall::probe_policy(&s).await {
        Ok(v) => v,
        Err(e) => return e.into_response(),
    };
    if !s.doh.probe.configure(version, enabled) {
        return next.run(request).await;
    }
    let peer = match request.extensions().get::<ConnectInfo<SocketAddr>>() {
        Some(v) => v.0,
        None => {
            return Error(StatusCode::SERVICE_UNAVAILABLE, "来源 IP 无法识别".into())
                .into_response();
        }
    };
    let ip = crate::client_ip(&s, request.headers(), peer);
    let address = match ip.parse::<IpAddr>() {
        Ok(v) => crate::subscription_access::normalize(v),
        Err(_) => {
            return Error(StatusCode::SERVICE_UNAVAILABLE, "来源 IP 无法识别".into())
                .into_response();
        }
    };
    let event = Attempt {
        ip: address.to_string(),
        ua: request
            .headers()
            .get(header::USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned(),
        ..Default::default()
    };
    let method_ok = request.method() == Method::GET || request.method() == Method::POST;
    let (mut parts, body) = request.into_parts();
    let token = Path::<String>::from_request_parts(&mut parts, &s)
        .await
        .ok()
        .map(|Path(t)| t)
        .unwrap_or_default();
    let valid_format = token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit());
    // Path extraction normalizes percent-encoding. Only a fixed-size digest is retained.
    let key = (
        address,
        if valid_format {
            Sha256::digest(token.as_bytes()).into()
        } else {
            [0; 32]
        },
    );
    if !method_ok {
        let mut response =
            Error(StatusCode::METHOD_NOT_ALLOWED, "仅支持 GET 或 POST".into()).into_response();
        response
            .headers_mut()
            .insert(header::ALLOW, "GET, POST".parse().unwrap());
        return record_failure(
            &s,
            version,
            key,
            Failure::Malformed,
            false,
            event,
            "invalid",
            response,
        );
    }
    if valid_format && s.doh.probe.missing(version, key.1, Instant::now()) {
        return record_failure(
            &s,
            version,
            key,
            Failure::Unknown,
            false,
            event,
            "denied",
            Error(StatusCode::FORBIDDEN, "DoH 授权无效".into()).into_response(),
        );
    }
    parts.extensions.insert(Enabled);
    let mut response = next.run(Request::from_parts(parts, body)).await;
    let observed = response.extensions_mut().remove::<Observation>();
    let event = observed.as_ref().map(|v| v.event.clone()).unwrap_or(event);
    let outcome = observed.as_ref().map(|v| v.outcome).unwrap_or("invalid");
    let status = response.status();
    let kind = match status {
        StatusCode::FORBIDDEN if !event.blocked_by.is_empty() => None,
        StatusCode::FORBIDDEN if event.user_id > 0 => Some(Failure::KnownDenied),
        StatusCode::FORBIDDEN if valid_format => Some(Failure::Unknown),
        StatusCode::FORBIDDEN
        | StatusCode::BAD_REQUEST
        | StatusCode::METHOD_NOT_ALLOWED
        | StatusCode::PAYLOAD_TOO_LARGE
        | StatusCode::UNSUPPORTED_MEDIA_TYPE
        | StatusCode::UNPROCESSABLE_ENTITY => Some(Failure::Malformed),
        _ => None,
    };
    if let Some(kind) = kind {
        return record_failure(
            &s,
            version,
            key,
            kind,
            kind == Failure::Unknown,
            event,
            outcome,
            response,
        );
    }
    if status.is_success() || !event.blocked_by.is_empty() {
        s.doh.probe.success(version, key);
    }
    // Extraction errors have no resolver observation; temporary resource failures
    // and upstream errors never count as probes. Record each query at most once.
    if observed.is_some() {
        s.doh.monitor.record(event, outcome);
    }
    response
}
