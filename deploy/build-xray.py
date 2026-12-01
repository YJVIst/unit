#!/usr/bin/env python3
"""Build pinned Xray with managed authorization, accounting and audit integration."""
import argparse, hashlib, json, os, pathlib, re, subprocess, tarfile, tempfile, urllib.request
from archive import extract_tar
p = argparse.ArgumentParser(description=__doc__)
p.add_argument('--output-dir', default='release')
p.add_argument('--arch', choices=['amd64', 'arm64', 'all'], default='all')
a = p.parse_args()
out = pathlib.Path(a.output_dir).resolve(); out.mkdir(parents=True, exist_ok=True)
toolchain = subprocess.check_output(['go','version'],text=True).strip()
match = re.search(r'go(\d+)\.(\d+)\.(\d+)', toolchain)
if not match or tuple(map(int,match.groups())) < (1,27,3):
    raise SystemExit('Xray requires Go 1.27.3+ (crypto/x509 security fix); set GOTOOLCHAIN=go1.27.3')
version = '26.10.29'; source = 'https://codeload.github.com/XTLS/Xray-core/tar.gz/refs/tags/v'+version
expected = 'ee22c6f21855f70a52e19bff02fa71f4b28ce071d83ff9154fafcaa0f315a642'
with tempfile.TemporaryDirectory(prefix='astriva-xray-build-') as temp:
    root = pathlib.Path(temp); data = urllib.request.urlopen(source, timeout=120).read()
    if hashlib.sha256(data).hexdigest() != expected: raise SystemExit('Pinned Xray checksum mismatch')
    archive = root/'upstream.tar.gz'; archive.write_bytes(data); extract_tar(archive, root)
    work = root/('Xray-core-'+version)
    subprocess.run(['python3', str(pathlib.Path(__file__).with_name('patch-xray.py')), str(work)], check=True)
    manifest = {'version':version+'-yjunit.1','source':source,'source_sha256':expected,'license':'MPL-2.0','go_version':subprocess.check_output(['go','version'],text=True).strip(),'files':{}}
    for arch in (['amd64','arm64'] if a.arch=='all' else [a.arch]):
        name = 'xray-linux-'+arch
        subprocess.run(['go','build','-mod=readonly','-trimpath','-ldflags','-s -w -X github.com/xtls/xray-core/core.build=Astriva','-o',str(out/name),'./main'],cwd=work,env={**os.environ,'CGO_ENABLED':'0','GOOS':'linux','GOARCH':arch},check=True)
        manifest['files'][name] = hashlib.sha256((out/name).read_bytes()).hexdigest()
    with tarfile.open(out/'xray-source.tar.gz','w:gz') as t: t.add(work,arcname='Xray-core-'+version)
    manifest['patched_source_sha256'] = hashlib.sha256((out/'xray-source.tar.gz').read_bytes()).hexdigest()
    (out/'xray-LICENSE').write_bytes((work/'LICENSE').read_bytes())
    (out/'xray-build.json').write_text(json.dumps(manifest,indent=2)+'\n')
print('Xray binaries, corresponding source, license and manifest saved in',out)
