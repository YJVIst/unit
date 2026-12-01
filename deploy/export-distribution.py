#!/usr/bin/env python3
"""Copy only install/update runtime files into the binary distribution checkout."""
import argparse
from pathlib import Path
from distribution import export_runtime

p = argparse.ArgumentParser(description=__doc__)
p.add_argument('--output', type=Path, required=True)
a = p.parse_args()
root = Path(__file__).resolve().parent.parent
if any((a.output / name).exists() for name in ('src', 'agent', 'protocol', 'doh', 'web', 'migrations', 'Cargo.toml')):
    raise SystemExit('Refusing to export into an application source checkout')
export_runtime(root, a.output)
print('Exported deployment runtime files; documentation and git history were preserved')
