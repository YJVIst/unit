#!/usr/bin/env python3
"""Release-source separation and safe bootstrap extraction, no live services."""
import importlib.util,pathlib,tempfile,tarfile,io,json,hashlib
root=pathlib.Path(__file__).resolve().parent.parent

def module(name,file):
 spec=importlib.util.spec_from_file_location(name,root/'deploy'/file);m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m);return m
b=module('bootstrap','node-bootstrap.py');m=module('maintenance','maintenance.py')
seen=[]
def remote(url,limit,path=None):
 seen.append(url)
 return json.dumps({'tag_name':'v0.10.3','assets':[{'name':'components.json'}],'html_url':url,'published_at':'now'}).encode()
m.remote=remote
m.asset_remote=lambda asset,limit:json.dumps({"version":"v0.10.3","edition":"community"}).encode()
m.release(node=True);m.release();m.release(node=True)
assert len(seen)==2 and 'Astriva-node/releases/latest' in seen[0] and 'Astriva/releases/latest' in seen[1]
assert 'astriva-agent' not in (root/'deploy/package-release.py').read_text()
with tempfile.TemporaryDirectory() as td:
 p=pathlib.Path(td)
 for i,(name,kind) in enumerate([('../outside',tarfile.REGTYPE),('/etc/passwd',tarfile.REGTYPE),('link',tarfile.SYMTYPE),('device',tarfile.CHRTYPE)]):
  archive=p/f'{i}.tar.gz'
  with tarfile.open(archive,'w:gz') as t:
   item=tarfile.TarInfo(name);item.type=kind;item.linkname='/etc/passwd';item.size=1 if kind==tarfile.REGTYPE else 0;t.addfile(item,io.BytesIO(b'x') if item.size else None)
  try:b.extract(archive,p/f'extract{i}')
  except RuntimeError:pass
  else:raise AssertionError('unsafe archive accepted')
 for url in ['http://github.com/a','https://github.com.evil.test/a','https://a:b@github.com/a','https://127.0.0.1/a','https://github.com:8443/a']:assert not b.safe(url)
print('PASS independent repository/cache routing, controller excludes node artifacts, bootstrap URL and archive boundary')
