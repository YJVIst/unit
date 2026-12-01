#!/usr/bin/env python3
"""Audit the lockfile, allowing only an advisory in a proven unbuilt optional driver.
Requires cargo-audit. If the MySQL driver or RSA becomes enabled, stop and review.
"""
import os, pathlib, subprocess
os.chdir(pathlib.Path(__file__).resolve().parent.parent)
cargo = os.environ.get('CARGO', 'cargo')
tree = subprocess.run([cargo, 'tree', '--workspace', '--all-features', '--locked', '--target', 'all', '-e', 'normal,build,dev', '--prefix', 'none'], capture_output=True, text=True, check=True).stdout
for line in tree.splitlines():
    if line.startswith(('rsa ', 'sqlx-mysql ')):
        raise SystemExit('RSA/MySQL is enabled: remove the audit exception and review RUSTSEC-2023-0071')
print('Verified: RSA and SQLx MySQL are not in any active target dependency graph.', flush=True)
# SQLx optional MySQL dependencies exist in Cargo.lock, even with default-features=false.
# The PostgreSQL-only binary does not compile or use the affected RSA implementation.
subprocess.run([cargo, 'audit', '--ignore', 'RUSTSEC-2023-0071'], check=True)
