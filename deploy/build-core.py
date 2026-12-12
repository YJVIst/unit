#!/usr/bin/env python3
"""Build the pinned upstream sing-box with the statistics API required by Astriva."""
import argparse,hashlib,json,os,pathlib,subprocess,tarfile,tempfile,urllib.request
from archive import extract_tar
parser=argparse.ArgumentParser()
parser.add_argument('--output-dir',default='release')
parser.add_argument('--arch',choices=['amd64','arm64','all'],default='all')
args=parser.parse_args();output=pathlib.Path(args.output_dir).resolve();output.mkdir(parents=True,exist_ok=True)
version='1.14.7';build_version=version+'-yjunit.5';source='https://codeload.github.com/SagerNet/sing-box/tar.gz/refs/tags/v'+version
expected='f8f226d3facdb90f93e6b1d5a134e5cdb495a201e92a35a5e30386c4eadd12be'
with tempfile.TemporaryDirectory(prefix='astriva-core-build-') as temp:
 root=pathlib.Path(temp);data=urllib.request.urlopen(source,timeout=120).read()
 if hashlib.sha256(data).hexdigest()!=expected:raise SystemExit('Upstream archive checksum mismatch; review the pinned source before rebuilding')
 archive=root/'source.tar.gz';archive.write_bytes(data)
 extract_tar(archive,root)
 subprocess.run(['python3',str(pathlib.Path(__file__).with_name('patch-core.py')),str(root/('sing-box-'+version))],check=True)
 manifest={'version':build_version,'upstream_version':version,'source':source,'source_sha256':expected,'tags':['with_v2ray_api','with_acme','with_quic','with_clash_api','with_utls'],'go_version':subprocess.check_output(['go','version'],text=True).strip(),'files':{}}
 for arch in (['amd64','arm64'] if args.arch=='all' else [args.arch]):
  name='sing-box-linux-'+arch
  subprocess.run(['go','build','-trimpath','-tags',','.join(manifest['tags']),'-ldflags','-s -w -X github.com/sagernet/sing-box/constant.Version='+build_version,'-o',str(output/name),'./cmd/sing-box'],cwd=root/('sing-box-'+version),env={**os.environ,'CGO_ENABLED':'0','GOOS':'linux','GOARCH':arch},check=True)
  manifest['files'][name]=hashlib.sha256((output/name).read_bytes()).hexdigest()
 with tarfile.open(output/'sing-box-source.tar.gz','w:gz') as t:t.add(root/('sing-box-'+version),arcname='sing-box-'+version)
 manifest['patched_source_sha256']=hashlib.sha256((output/'sing-box-source.tar.gz').read_bytes()).hexdigest()
 manifest['patch']='Astriva authenticated per-user IP admission, bounded plaintext content rules and loopback connection metadata; see patch-core.py'
 (output/'sing-box-LICENSE').write_bytes((root/('sing-box-'+version)/'LICENSE').read_bytes())
 (output/'sing-box-build.json').write_text(json.dumps(manifest,indent=2)+'\n')
print('Core binaries, matching source archive, license and manifest saved in',output)
