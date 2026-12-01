#!/usr/bin/env python3
"""Real legacy environment/session compatibility, new-cookie precedence and CSRF."""
from pathlib import Path
s=Path(__file__).with_name('api.py').read_text();exec(compile(s[:s.index('\ntry:\n start();')],str(Path(__file__).with_name('api.py')),'exec'))
# Old service configuration works without resetting any encryption key.
for k in list(env):
 if k.startswith('ASTRIVA_'):env['YJUNIT_'+k[8:]]=env.pop(k)
try:
 start();a=Client();a.call('/login','POST',{'email':email,'password':secret},headers={'X-Requested-With':'YJunit'});admin=a.call('/me')[0]['user']['id'];old=next(c.value for c in a.jar if c.name=='astriva-session')
 x=Client();assert x.call('/me',headers={'Cookie':'yjunit-session='+old})[0]['user']['id']==admin
 u=Client();pw='Brand-fixture-password-2026';uid=u.call('/register','POST',{'email':'brand@example.test','name':'Brand','password':pw},201)[0]['user']['id'];u.login('brand@example.test',pw);new=next(c.value for c in u.jar if c.name=='astriva-session')
 for cookie in ['yjunit-session='+old+'; astriva-session='+new,'astriva-session='+new+'; yjunit-session='+old]:
  c=Client();assert c.call('/me',headers={'Cookie':cookie})[0]['user']['id']==uid;c.call('/admin/stats',status=403,headers={'Cookie':cookie})
 Client().call('/me',status=401,headers={'Cookie':'yjunit-session='+old+'; astriva-session='+'0'*64})
 Client().call('/sessions/revoke-all','POST',{},403,{'Cookie':'yjunit-session='+old,'X-Requested-With':'YJunit'})
 print('PASS old environment and request header, legacy sessions, new-cookie precedence, invalid new-cookie rejection, role and CSRF boundaries')
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
