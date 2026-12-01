#!/usr/bin/env python3
"""Endpoint hardening regression: isolated *_test DB; optional loopback TLS SMTP.
Includes real browser checks; never targets production or sends to real recipients.
"""
from pathlib import Path
import sys, os, json, re, time, urllib.request, urllib.error, urllib.parse
import socket, socketserver, ssl, threading, email, email.policy
repo=Path(__file__).resolve().parent.parent
fixture=(repo/'tests/api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(repo/'tests/api.py'),'exec'))
import email as email_lib
source=(repo/'tests/tickets_mail.py').read_text().replace('email.message_from_bytes','email_lib.message_from_bytes').replace('email.policy.default','email_lib.policy.default')
exec(source[source.index('captured=[];smtp=None'):source.index('\ntry:\n state[')])
def config(**changes):
 v=a.call('/admin/security-settings')[0]
 return a.call('/admin/security-settings','PUT',{'version':v['version'],'config':v['config']|changes})
def raw(c,path,method='GET',body=None,headers=None):
 h={'Origin':origin,'X-Requested-With':'Astriva','X-CSRF-Token':c.csrf}
 if body is not None:h['Content-Type']='application/json'
 h.update(headers or {})
 try:r=c.op.open(urllib.request.Request(origin+path,method=method,data=json.dumps(body).encode() if body is not None else None,headers=h),timeout=15)
 except urllib.error.HTTPError as e:r=e
 return r.status,r.headers,r.read()
def wait_for(fn,seconds=15):
 end=time.monotonic()+seconds
 while time.monotonic()<end:
  v=fn()
  if v:return v
  time.sleep(.1)
 raise AssertionError('Timed out')
try:
 start();a=Client();a.login(email,secret);anon=Client();u=Client();pw='Endpoint-user-password-2026'
 uid=u.call('/register','POST',{'email':'boundary@example.test','name':'Boundary','password':pw},201)[0]['user']['id'];u.login('boundary@example.test',pw)
 settings=a.call('/admin/settings')[0];hostile='</title><script>window.INJECTED=1</script><img src=x onerror=alert(1)>'
 a.call('/admin/settings','PUT',settings|{'announcement':hostile,'site_name':'Boundary site'})
 public,headers=anon.call('/public');assert set(public['appearance'])=={'theme','icon'} and 'announcement' not in public and headers['cache-control']=='no-store'
 anon.call('/member-site',status=401);assert u.call('/member-site')[0]=={'announcement':hostile};assert anon.call('/health')[0]=={'status':'ok'}
 passed('public allowlist; announcement requires login; health does not disclose version')
 asset='/'+str(next((repo/'web/dist/admin-assets').glob('*.js')).relative_to(repo/'web/dist'))
 for c,status in [(anon,401),(u,403),(a,200)]:
  for method in ['GET','HEAD']:
   st,h,b=raw(c,asset,method);assert st==status and h['cache-control']=='no-store' and h['x-content-type-options']=='nosniff',(st,dict(h))
   if method=='HEAD':assert b==b''
 for path in ['//'+asset.lstrip('/'),'/admin-assets/missing.js']:
  st,h,_=raw(anon,path);assert st==401 and h['cache-control']=='no-store',(path,st,dict(h))
 for path in ['/assets/../admin-assets/'+asset.rsplit('/',1)[1],'/assets/%2e%2e/admin-assets/'+asset.rsplit('/',1)[1],'/admin-assets%2f'+asset.rsplit('/',1)[1],'/../.env','/.env','/src/main.rs',asset+'.map']:
  st,h,b=raw(anon,path);assert st in [401,404],(path,st);assert b'function' not in b and b'DATABASE_URL=' not in b
 for p in (repo/'web/dist/assets').glob('*.js'):
  assert not re.search(r'/admin/(?:users|stats|servers|nodes|security-settings|audit|updates)',p.read_text()),p
 assert 'admin-assets' not in raw(anon,'/')[2].decode()
 adminid=a.call('/me')[0]['user']['id'];sql(f"UPDATE users SET role='user' WHERE id={adminid}");assert raw(a,asset)[0]==403;sql(f"UPDATE users SET role='admin' WHERE id={adminid}");assert raw(a,asset)[0]==200
 st,h,_=raw(u,'/api/profile','PATCH',{'name':'No write'},{'Origin':'https://evil.example.test'});assert st==403 and h['cache-control']=='no-store' and h['content-security-policy'] and h['x-content-type-options']=='nosniff'
 assert u.call('/me')[0]['user']['name']=='Boundary'
 passed('GET/HEAD protected chunks, role recheck, traversal rejection, public bundle separation and headers on rejected Origin')
 before=sql('SELECT count(*) FROM users')
 for payload in ["' OR 1=1--", "'; DROP TABLE users;--", '${IFS}$(id)', '<script>alert(1)</script>']:
  result=a.call('/admin/users?q='+urllib.parse.quote(payload))[0];assert result['total']==0
  a.call('/admin/audit?action='+urllib.parse.quote(payload))
 assert sql('SELECT count(*) FROM users')==before
 t=next(x for x in a.call('/admin/mail-templates')[0]['items'] if x['kind']=='verification')
 a.call('/admin/mail-templates/verification/preview','POST',{'subject':'bad\r\nBcc: leak@example.test','body':t['body'],'enabled':True},400)
 rendered=a.call('/admin/mail-templates/verification/preview','POST',{'subject':'Safe','body':t['body']+'\n'+hostile,'enabled':True})[0]
 assert '<script>' not in rendered['html'] and '&lt;script&gt;' in rendered['html']
 passed('SQL search/filter inputs remain data; mail header injection rejected and HTML escaped')
 settings=a.call('/admin/settings')[0]
 brand='<script>x=1</script>'
 a.call('/admin/settings','PUT',settings|{'site_name':brand})
 page=raw(anon,'/')[2].decode();assert '<title>'+brand not in page and '&lt;script&gt;x=1&lt;/script&gt;' in page
 settings=a.call('/admin/settings')[0];a.call('/admin/settings','PUT',settings|{'site_name':'Boundary site'})
 for url in ['javascript:alert(1)','data:text/html,<script>alert(1)</script>']:
  settings=a.call('/admin/settings')[0];a.call('/admin/settings','PUT',settings|{'tos_url':url},400)
 appearance=a.call('/operation-settings')[0]
 a.call('/operation-settings','PUT',appearance|{'config':appearance['config']|{'icon':'data:image/svg+xml;base64,PHN2Zz48L3N2Zz4='}},400)
 for bad_origin in ['https://127.0.0.1','http://example.test','https://user:password@example.test','https://example.test/$(id)']:
  a.call('/admin/domains','POST',{'origin':bad_origin},400)
 passed('branding escaped in HTML; active icon and unsafe TOS schemes rejected; domain injection and literal private IP rejected')

 config(smtp_host='127.0.0.1',smtp_port=1,smtp_security='tls',smtp_from='sender@example.test',email_verification=True)
 assert anon.call('/register/email-code','POST',{'email':'boundary@example.test'})[0]==anon.call('/register/email-code','POST',{'email':'queue@example.test'})[0]=={'ok':True}
 assert sql("SELECT count(*) FROM email_codes WHERE email='boundary@example.test'")=='0'
 assert sql("SELECT encrypted_code FROM email_codes WHERE email='queue@example.test'").startswith('v1:')
 for attempt in range(1,4):
  sql("UPDATE email_codes SET next_delivery=now() WHERE email='queue@example.test'")
  wait_for(lambda:int(sql("SELECT delivery_attempts FROM email_codes WHERE email='queue@example.test'"))>=attempt)
 time.sleep(5.2);assert sql("SELECT delivery_attempts FROM email_codes WHERE email='queue@example.test'")=='3'
 sql("UPDATE email_codes SET expires_at=now()-interval '1 second' WHERE email='queue@example.test'");wait_for(lambda:sql("SELECT count(*) FROM email_codes WHERE email='queue@example.test'")=='0')
 passed('SMTP failure has identical known/unknown response; encrypted persistent queue; bounded retries and expiry cleanup')
 host=os.environ.get('ASTRIVA_TEST_SMTP_NAME')
 assert host, 'Real loopback TLS delivery required for this regression'
 assert all(x[4][0] in ['127.0.0.1','::1'] for x in socket.getaddrinfo(host,None))
 smtp=TLSServer(('127.0.0.1',0),SMTP);smtp.context=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);smtp.context.load_cert_chain(os.environ['ASTRIVA_TEST_SMTP_CERT'],os.environ['ASTRIVA_TEST_SMTP_KEY']);threading.Thread(target=smtp.serve_forever,daemon=True).start()
 sql('DELETE FROM rate_limits');anon.call('/register/email-code','POST',{'email':'deliver@example.test'})
 # Persist a not-yet-delivered challenge across a real process restart.
 process.terminate();process.wait(timeout=10);start();config(smtp_host=host,smtp_port=smtp.server_address[1]);sql("UPDATE email_codes SET next_delivery=now() WHERE email='deliver@example.test'")
 m=wait_for(lambda:next((m for recipients,m in captured if 'deliver@example.test' in recipients),None))
 code=re.search(r'(?m)^([0-9]{6})\s*$',m.get_body(preferencelist=('plain',)).get_content()).group(1)
 wait_for(lambda:sql("SELECT delivered AND encrypted_code='' FROM email_codes WHERE email='deliver@example.test'")=='t')
 data={'email':'deliver@example.test','name':'Delivered','password':pw,'email_code':code}
 anon.call('/register','POST',data,201);anon.call('/register','POST',data,400)
 assert sql("SELECT count(*) FROM email_codes WHERE email='deliver@example.test'")=='0'
 passed('actual trusted TLS delivery after restart; encrypted value cleared; delivered code registers once')
 config(email_verification=False,smtp_host='')
 fixture=root/'boundary-browser.json';fixture.write_text(json.dumps({'origin':origin,'email':email,'password':secret,'user':'boundary@example.test','user_password':pw,'asset':asset,'output':str(root)}));fixture.chmod(0o600)
 subprocess.run(['node',str(repo/'tests/endpoint-boundaries-browser.mjs'),str(fixture)],check=True)
 a.call('/logout','POST',{});assert raw(a,asset)[0]==401
 (root/'result.json').write_text(json.dumps(checks,ensure_ascii=False,indent=2));print('Artifacts:',root)
finally:
 if smtp:smtp.shutdown();smtp.server_close()
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
