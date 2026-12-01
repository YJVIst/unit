#!/usr/bin/env python3
"""Controller delivers only credential bootstrap; executable files come from GitHub."""
import pathlib,re,urllib.request,urllib.error
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
try:
 start();a=Client();a.login(email,secret)
 r=a.call('/admin/servers','POST',dict(name='delivery fixture'))[0]
 base=re.search(r"'(https?://[^']+)/install.sh'",r['command']).group(1)
 script=urllib.request.urlopen(base+'/install.sh').read().decode()
 assert 'YJVIst/Astriva-node' in script and 'xray_path' in script and 'SHA256SUMS' in script
 for name in ['xray-linux-amd64','astriva-agent-linux-amd64','sing-box-linux-amd64','maintenance','setup']:
  try:urllib.request.urlopen(base+'/'+name)
  except urllib.error.HTTPError as e:assert e.code==400
  else:raise AssertionError('controller served node artifacts')
 sql('DELETE FROM install_tickets')
 try:urllib.request.urlopen(base+'/install.sh')
 except urllib.error.HTTPError as e:assert e.code==400
 else:raise AssertionError('revoked install ticket still usable')
 print('PASS controller has no binary delivery endpoints; GitHub bootstrap and ticket revocation enforced')
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
