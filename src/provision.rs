use crate::{Api, App, bad, secrets};
use axum::{
    extract::{Path, State},
    response::IntoResponse,
};

pub async fn download_install(
    State(s): State<App>,
    Path((ticket, file)): Path<(String, String)>,
) -> Api<axum::response::Response> {
    if file != "install.sh" || ticket.len() != 64 || !ticket.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(bad("安装链接无效"));
    }
    let config:Option<String>=sqlx::query_scalar("SELECT t.agent_config FROM install_tickets t JOIN servers s ON s.id=t.server_id WHERE t.token_hash=$1 AND t.expires_at>now() AND NOT s.deleted AND s.enabled AND t.agent_token_hash=s.token_hash").bind(secrets::digest(&ticket)).fetch_optional(&s.db).await?;
    let config = secrets::open(
        &s,
        &config.ok_or_else(|| bad("安装链接已失效，请重新生成"))?,
    )?;
    // Only credentials and bootstrap code come from the controller. All executable
    // node artifacts are verified against the independent GitHub release manifest.
    let script = format!(
        r#"#!/bin/sh
set -eu
umask 077
[ "$(id -u)" = 0 ] || {{ echo 'Run as root'; exit 1; }}
command -v systemctl >/dev/null || {{ echo 'systemd is required'; exit 1; }}
d=$(mktemp -d)
trap 'rm -rf -- "$d"' EXIT
cd "$d"
python_bin=
for candidate in python3 python3.12 python3.11 python3.10 python3.9; do
 if command -v "$candidate" >/dev/null 2>&1 && "$candidate" -c 'import sys; assert sys.version_info >= (3,9)' 2>/dev/null; then python_bin=$(command -v "$candidate"); break; fi
done
if [ -z "$python_bin" ]; then
 if command -v apt-get >/dev/null 2>&1; then apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y python3 ca-certificates
 elif command -v dnf >/dev/null 2>&1; then dnf install -y python3.11 ca-certificates
 elif command -v yum >/dev/null 2>&1; then yum install -y python3.11 ca-certificates
 elif command -v zypper >/dev/null 2>&1; then zypper --non-interactive install python311 ca-certificates
 else echo 'Install Python 3.9+ and ca-certificates'; exit 1; fi
 for candidate in python3 python3.12 python3.11 python3.10 python3.9; do
  if command -v "$candidate" >/dev/null 2>&1 && "$candidate" -c 'import sys; assert sys.version_info >= (3,9)' 2>/dev/null; then python_bin=$(command -v "$candidate"); break; fi
 done
fi
[ -n "$python_bin" ] || {{ echo 'Python 3.9+ is required'; exit 1; }}
cat > config.json <<'ASTRIVA_CONFIG'
{config}
ASTRIVA_CONFIG
cat > bootstrap.py <<'ASTRIVA_BOOTSTRAP'
{}
ASTRIVA_BOOTSTRAP
"$python_bin" bootstrap.py
"#,
        include_str!("../deploy/node-bootstrap.py")
    );
    Ok((
        [
            ("content-type", "application/octet-stream"),
            ("cache-control", "no-store"),
            ("referrer-policy", "no-referrer"),
        ],
        script,
    )
        .into_response())
}
