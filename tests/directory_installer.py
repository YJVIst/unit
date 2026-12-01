#!/usr/bin/env python3
"""Directory installer security boundaries without mutating host services."""
import importlib.util,pathlib,tempfile,json,os,unittest.mock as mock
root=pathlib.Path(__file__).resolve().parent.parent
spec=importlib.util.spec_from_file_location('directory',root/'deploy/install-directory.py');m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m)
with tempfile.TemporaryDirectory(prefix='astriva-directory-test-') as tmp:
 p=pathlib.Path(tmp)
 # /tmp may be writable: use mocks to test input and topology separately.
 for name in ['/safe/a\nService','/safe/a%b','/safe/a:b','/safe/../other','/safe/a"b','relative']:
  try:m.safe_path(pathlib.Path(name))
  except RuntimeError:pass
  else:raise AssertionError(name)
 for value in ['127.0.0.1','::1','db.example.com']:assert m.hostname(value)==value
 for value in ['db;DROP TABLE users','host/path','host@evil','db\n','']:
  try:m.hostname(value)
  except RuntimeError:pass
  else:raise AssertionError(value)
 text=m.unit(pathlib.Path('/root/应用 空格/.astriva'))
 assert 'ProtectHome=tmpfs' in text and 'BindReadOnlyPaths=' in text and 'EnvironmentFile=/root/应用 空格/.astriva/astriva.env' in text
 assert 'ASTRIVA_DATA_KEY' not in m.snippet(19221) and 'proxy_pass http://127.0.0.1:19221' in m.snippet(19221)
 calls=[]
 class Status:
  def __init__(self,installed):self.returncode=0 if installed else 1;self.stdout='install ok installed' if installed else '';self.stderr=''
 with mock.patch.object(m.subprocess,'run',side_effect=lambda args,**k:Status(args[-1]=='existing')),mock.patch.object(m,'run',side_effect=lambda args,**k:calls.append(args)):
  m.apt_missing(['existing']);assert calls==[]
  m.apt_missing(['existing','missing']);assert calls[-1]==['apt-get','install','-y','missing']
 # Tampered packages never reach an executable helper; unlisted content is excluded.
 bundle=p/'bundle';bundle.mkdir();(bundle/'bin').mkdir();(bundle/'bin/astriva').write_bytes(b'fixture');(bundle/'unexpected').write_text('not trusted')
 import hashlib
 manifest={'version':'v0.0.1','arch':m.maintenance.arch(),'files':{'bin/astriva':hashlib.sha256(b'fixture').hexdigest()}}
 (bundle/'release.json').write_text(json.dumps(manifest));assert m.verify_bundle(bundle)==manifest
 frozen=m.freeze_bundle(bundle,manifest,p/'frozen');assert not (frozen/'unexpected').exists();assert (frozen/'releases').is_dir() and not list((frozen/'releases').iterdir())
 (bundle/'bin/astriva').write_bytes(b'tampered')
 try:m.verify_bundle(bundle)
 except RuntimeError:pass
 else:raise AssertionError('tampered bundle accepted')
 print('PASS directory/control-character/path traversal boundaries, host validation, private service mounts, snippet and dependency reuse')
