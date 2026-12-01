#!/usr/bin/env python3
"""Exercise the extractor used with older distribution Python versions."""
import io,pathlib,sys,tarfile,tempfile
sys.path.insert(0,str(pathlib.Path(__file__).resolve().parents[1]/'deploy'))
from archive import extract_tar
with tempfile.TemporaryDirectory() as tmp:
 root=pathlib.Path(tmp)
 for name,typ in [('regular',tarfile.REGTYPE),('../escape',tarfile.REGTYPE),('/absolute',tarfile.REGTYPE),('link',tarfile.SYMTYPE),('device',tarfile.CHRTYPE)]:
  archive=root/'input.tar'
  with tarfile.open(archive,'w') as t:
   m=tarfile.TarInfo(name);m.type=typ;m.mode=0o4755
   if typ==tarfile.REGTYPE:m.size=4;t.addfile(m,io.BytesIO(b'test'))
   else:m.linkname='../escape';t.addfile(m)
  try:extract_tar(archive,root/'output')
  except ValueError:assert name!='regular'
  else:assert name=='regular' and (root/'output/regular').read_bytes()==b'test' and (root/'output/regular').stat().st_mode&0o7777==0o755
 assert not (root/'escape').exists()
print('PASS extraction: regular files, executable mode, traversal/absolute/link/device rejection and no setuid bits')
