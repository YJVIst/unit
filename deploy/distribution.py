"""Shared allowlist for the binary repository and installable archives."""
from pathlib import Path
import shutil

RUNTIME_FILES = (
    'install.sh', 'install-baota.sh', 'install-local.sh', 'LICENSE', 'NOTICE', 'components.json',
    'deploy/archive.py', 'deploy/install.py', 'deploy/install-directory.py',
    'deploy/install-baota.py', 'deploy/configure-maintenance.py', 'deploy/maintenance.py',
    'deploy/snapshot-pg-client.py', 'deploy/baota-cloudflare.py',
    'deploy/certbot-reload-nginx.sh',
    'deploy/baota-proxy.conf.example', 'deploy/nginx.conf.example',
    'deploy/doh-cloudflare-realip.conf.example',
    'deploy/astriva.service', 'deploy/astriva.env.example',
)

def export_runtime(source: Path, destination: Path):
    if source.resolve() == destination.resolve():
        raise ValueError('Distribution output must differ from the source checkout')
    for name in RUNTIME_FILES:
        target = destination / name
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source / name, target)
