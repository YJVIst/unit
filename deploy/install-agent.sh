#!/bin/sh
# Invoked inside a private staging directory containing verified binaries and config.json.
set -eu
[ "$(id -u)" = 0 ] || { echo 'Root is required'; exit 1; }
command -v systemctl >/dev/null || { echo 'systemd is required'; exit 1; }
if [ -d /etc/astriva-agent ] && [ ! -f /etc/astriva-agent/managed-by-astriva ]; then
 echo 'Existing unmanaged /etc/astriva-agent found; refusing to overwrite'; exit 1
fi
if [ -e /etc/yjunit-agent ]; then
 echo '检测到旧版被控。请先在原主控更新该被控，等待自动迁移到 Astriva；或先按原卸载流程清理。不会启动第二套节点服务。'; exit 1
fi
if [ -f /usr/local/lib/astriva-maintenance/agent.py ] && ! grep -Fxq "EDITION='community'" /usr/local/lib/astriva-maintenance/agent.py; then
 echo '本机已有另一发行渠道的被控，请使用原主控维护。'; exit 1
fi
sha256sum -c SHA256SUMS
./astriva-agent --version >/dev/null
./sing-box version >/dev/null
./xray version >/dev/null
created_group=false
created_user=false
if ! getent group astriva-agent >/dev/null; then
 groupadd --system astriva-agent
 created_group=true
fi
if ! id astriva-agent >/dev/null 2>&1; then
 useradd --system --gid astriva-agent --home-dir /var/lib/astriva-agent --shell /usr/sbin/nologin astriva-agent
 created_user=true
fi
install -d -m 755 /usr/local/lib/astriva-agent
install -d -m 750 -o root -g astriva-agent /etc/astriva-agent
install -d -m 700 -o astriva-agent -g astriva-agent /var/lib/astriva-agent
if [ -f /etc/astriva-agent/config.json ]; then cp -p /etc/astriva-agent/config.json /etc/astriva-agent/config.previous.json; fi
install -m 755 astriva-agent /usr/local/lib/astriva-agent/astriva-agent.next
install -m 755 sing-box /usr/local/lib/astriva-agent/sing-box.next
install -m 755 xray /usr/local/lib/astriva-agent/xray.next
mv /usr/local/lib/astriva-agent/astriva-agent.next /usr/local/lib/astriva-agent/astriva-agent
mv /usr/local/lib/astriva-agent/sing-box.next /usr/local/lib/astriva-agent/sing-box
mv /usr/local/lib/astriva-agent/xray.next /usr/local/lib/astriva-agent/xray
install -m 640 -o root -g astriva-agent config.json /etc/astriva-agent/config.json
install -m 644 astriva-agent.service /etc/systemd/system/astriva-agent.service
touch /etc/astriva-agent/managed-by-astriva
if [ "$created_group" = true ] && [ "$created_user" = true ]; then
 (umask 077; printf '%s:%s\n' "$(id -u astriva-agent)" "$(id -g astriva-agent)" > /etc/astriva-agent/managed-service-account)
fi
systemctl daemon-reload
systemctl enable astriva-agent.service >/dev/null 2>&1
# Use a supported interpreter; distribution defaults may still be Python 3.6/3.8.
python_bin=
for candidate in python3 python3.12 python3.11 python3.10 python3.9; do
 if command -v "$candidate" >/dev/null 2>&1 && "$candidate" -c 'import sys; assert sys.version_info >= (3,9)' 2>/dev/null; then python_bin=$(command -v "$candidate"); break; fi
done
if [ -z "$python_bin" ]; then
 if command -v apt-get >/dev/null 2>&1; then apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y python3
 elif command -v dnf >/dev/null 2>&1; then dnf install -y python3.11
 elif command -v yum >/dev/null 2>&1; then yum install -y python3.11
 elif command -v zypper >/dev/null 2>&1; then zypper --non-interactive install python311
 else echo 'Install Python 3.9+ to enable managed updates'; exit 1; fi
 for candidate in python3 python3.12 python3.11 python3.10 python3.9; do
  if command -v "$candidate" >/dev/null 2>&1 && "$candidate" -c 'import sys; assert sys.version_info >= (3,9)' 2>/dev/null; then python_bin=$(command -v "$candidate"); break; fi
 done
fi
[ -n "$python_bin" ] || { echo 'Python 3.9+ is required for the update service'; exit 1; }
if true; then
 if ! command -v tc >/dev/null 2>&1 || ! command -v ip >/dev/null 2>&1; then
  if command -v apt-get >/dev/null 2>&1; then (apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y iproute2 kmod) || true
  elif command -v dnf >/dev/null 2>&1; then dnf install -y iproute kmod || true
  elif command -v yum >/dev/null 2>&1; then yum install -y iproute kmod || true
  elif command -v zypper >/dev/null 2>&1; then zypper --non-interactive install iproute2 kmod || true
  fi
 fi
fi
"$python_bin" tune-network.py --config config.json
systemctl restart astriva-agent.service
systemctl is-active --quiet astriva-agent.service
[ -d /usr/local/bin ] || install -d -m 755 /usr/local/bin
"$python_bin" maintenance.py --install-node-command
"$python_bin" configure-maintenance.py --role agent
echo 'Astriva agent and update service installed'
if [ "$(readlink /usr/local/bin/astriva || true)" = /usr/local/lib/astriva-agent/astriva-agent ]; then
 echo '查看日志：astriva log   查看状态：astriva status'
fi
