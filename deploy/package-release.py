#!/usr/bin/env python3
"""Package a built controller and deployment documentation; node artifacts ship separately."""
import argparse, hashlib, json, os, pathlib, shutil, tarfile, tempfile
from distribution import RUNTIME_FILES, export_runtime
p=argparse.ArgumentParser(description=__doc__)
p.add_argument('--controller',type=pathlib.Path,required=True)
p.add_argument('--node-dir',type=pathlib.Path,help=argparse.SUPPRESS) # legacy CI flag, deliberately unused
p.add_argument('--distribution',type=pathlib.Path,required=True,help='Matching YJVIst/Astriva binary-repository checkout (runtime and deployment documentation)')
p.add_argument('--arch',choices=['amd64','arm64'],required=True)
p.add_argument('--output',type=pathlib.Path,default=pathlib.Path('release'))
a=p.parse_args();root=pathlib.Path(__file__).resolve().parent.parent
components=json.loads((root/'components.json').read_text());version=components['version']
if json.loads((a.distribution/'components.json').read_text())!=components:
 raise SystemExit('Source and distribution component manifests differ')
for name in RUNTIME_FILES:
 if (root/name).read_bytes()!=(a.distribution/name).read_bytes():
  raise SystemExit('Distribution runtime is out of sync: '+name)
for name in ['README.md','docs/deployment-binary.md','docs/deployment-baota.md','docs/deployment-directory.md']:
 if not (a.distribution/name).is_file():raise SystemExit('Missing binary deployment documentation: '+name)
if (a.distribution/'docs/deployment-source.md').exists():raise SystemExit('Source deployment documentation belongs in unit')
a.output.mkdir(parents=True,exist_ok=True)
with tempfile.TemporaryDirectory(prefix='astriva-package-') as tmp:
 stage=pathlib.Path(tmp)/'Astriva';(stage/'bin').mkdir(parents=True);(stage/'releases').mkdir()
 shutil.copy2(a.controller,stage/'bin/astriva');(stage/'bin/astriva').chmod(0o755)
 shutil.copy2(stage/'bin/astriva',stage/'bin/yjunit') # pre-Astriva updater path; canonical installs use astriva
 export_runtime(root,stage)
 shutil.copytree(a.distribution/'docs',stage/'docs')
 shutil.copy2(a.distribution/'README.md',stage/'README.md')
 files={str(f.relative_to(stage)):hashlib.sha256(f.read_bytes()).hexdigest() for f in sorted(stage.rglob('*')) if f.is_file()}
 (stage/'release.json').write_text(json.dumps({'version':version,'arch':a.arch,'node_repository':'YJVIst/Astriva-node','files':files},indent=2)+'\n')
 dest=a.output/f'astriva-community-{version}-linux-{a.arch}.tar.gz'
 with tarfile.open(dest,'w:gz') as t:t.add(stage,arcname='Astriva')
 print(dest)
