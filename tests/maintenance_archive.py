#!/usr/bin/env python3
"""Reject archive paths/entry types that must never reach a privileged installer."""
import importlib.util,pathlib,tempfile,tarfile,io,json,os
root=pathlib.Path(__file__).resolve().parent.parent
spec=importlib.util.spec_from_file_location('maintenance',root/'deploy/maintenance.py');m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m)
with tempfile.TemporaryDirectory(prefix='astriva-maintenance-archive-') as tmp:
 p=pathlib.Path(tmp)
 def check(entries,valid=False,limit=1024):
  archive=p/'archive.tar'
  with tarfile.open(archive,'w') as t:
   for name,kind in entries:
    v=tarfile.TarInfo(name);v.type=kind
    if kind==tarfile.REGTYPE:v.size=4;t.addfile(v,io.BytesIO(b'test'))
    else:v.linkname='../../outside';t.addfile(v)
  target=p/os.urandom(8).hex()
  try:m.unpack(archive,target,limit)
  except m.Failure:assert not valid
  else:assert valid
 check([('Astriva/bin/astriva',tarfile.REGTYPE)],True)
 for entries in [[('../outside',tarfile.REGTYPE)],[('/etc/passwd',tarfile.REGTYPE)],[('Astriva/link',tarfile.SYMTYPE)],[('Astriva/hardlink',tarfile.LNKTYPE)],[('Astriva/device',tarfile.CHRTYPE)],[('x',tarfile.REGTYPE),('x',tarfile.REGTYPE)]]:check(entries)
 check([('x',tarfile.REGTYPE)],limit=3)
 assert not (p.parent/'outside').exists()
 for url in ['http://github.com/a','https://github.com.evil.test/a','https://user:pass@github.com/a','https://127.0.0.1/a','https://github.com:8443/a','file:///etc/passwd']:assert not m.safe_url(url)
 assert m.safe_url('https://github.com/YJVIst/Astriva/releases/download/v0.8.0/test')
 print('PASS privileged archive traversal/link/device/duplicate/size rejection and update URL boundary')
