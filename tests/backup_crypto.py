#!/usr/bin/env python3
"""Encrypted backup framing must reject corruption, truncation, wrong keys and reordering."""
import pathlib,tempfile,sys,subprocess,os
binary=str(pathlib.Path(sys.argv[1]).resolve())
with tempfile.TemporaryDirectory(prefix='astriva-crypto-') as tmp:
 r=pathlib.Path(tmp);source=r/'source';encrypted=r/'encrypted';plain=r/'plain';password=b'Test-backup-password-2026'
 def run(inp,out,decrypt=False,pw=password):
  return subprocess.run([binary,'backup-crypto','--input',str(inp),'--output',str(out)]+(['--decrypt'] if decrypt else []),input=pw,capture_output=True)
 for size in [0,1,1048576,2*1048576+37]:
  source.write_bytes(os.urandom(size));assert run(source,encrypted).returncode==0;assert encrypted.stat().st_mode&0o777==0o600
  assert run(encrypted,plain,True).returncode==0 and plain.read_bytes()==source.read_bytes();plain.unlink()
  wire=encrypted.read_bytes();variants=[wire[:-1],wire+b'X',wire[:35],wire[:60]+bytes([wire[60]^1])+wire[61:] if len(wire)>60 else wire[:10]+bytes([wire[10]^1])+wire[11:]]
  if size>1048576:
   n=int.from_bytes(wire[32:36],'big')+4;second=int.from_bytes(wire[32+n:36+n],'big')+4
   variants.append(wire[:32]+wire[32+n:32+n+second]+wire[32:32+n]+wire[32+n+second:])
  for i,data in enumerate(variants):
   corrupt=r/'corrupt';corrupt.write_bytes(data);assert run(corrupt,plain,True).returncode!=0 and not plain.exists(),(size,i)
  assert run(encrypted,plain,True,b'Wrong-backup-password').returncode!=0 and not plain.exists()
  assert run(source,encrypted).returncode!=0 and encrypted.read_bytes()==wire
  encrypted.unlink()
 print('PASS empty/multi-chunk backups, exact recovery, permissions, tamper/truncation/reordering/trailing-data/wrong-password rejection and no overwrite')
