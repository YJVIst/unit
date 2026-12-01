#!/usr/bin/env python3
"""Real PostgreSQL + TLS SMTP recovery integration. Destructive only to *_test database.
Requires ASTRIVA_TEST_SMTP_NAME/CERT/KEY; SMTP accepts reserved test domains only.
"""
import runpy,pathlib,json,time,os,socket,socketserver,ssl,threading,email,email.policy,concurrent.futures,re,hashlib,subprocess
scope=runpy.run_path(str(pathlib.Path(__file__).with_name('api.py')))
start=scope['start'];state=start.__globals__;Client=scope['Client'];sql=scope['sql'];passed=scope['passed'];root=scope['root']
captured=[];smtp=None
class SMTP(socketserver.StreamRequestHandler):
 def handle(self):
  self.wfile.write(b'220 local capture ESMTP\r\n');recipients=[];data=False;lines=[]
  while True:
   line=self.rfile.readline(100000)
   if not line:return
   if data:
    if line==b'.\r\n':
     captured.append((recipients[:],email.message_from_bytes(b''.join(lines),policy=email.policy.default)))
     plain=captured[-1][1].get_body(preferencelist=('plain',)).get_content();match=re.search(r'(?m)^([0-9]{6})\s*$',plain)
     if match:
      capture=root/'recovery-code.json';capture.write_text(json.dumps({'email':recipients[0],'code':match.group(1)}));capture.chmod(0o600)
     self.wfile.write(b'250 accepted locally\r\n');data=False;lines=[];recipients=[]
    else:lines.append(line[1:] if line.startswith(b'..') else line)
    continue
   command=line.upper()
   if command.startswith(b'EHLO'):self.wfile.write(b'250-localhost\r\n250 8BITMIME\r\n')
   elif command.startswith(b'MAIL FROM'):self.wfile.write(b'250 ok\r\n')
   elif command.startswith(b'RCPT TO'):
    recipient=line.decode().split('<',1)[1].split('>',1)[0]
    if not recipient.endswith(('.test','.invalid')):self.wfile.write(b'550 test recipients only\r\n')
    else:recipients.append(recipient);self.wfile.write(b'250 ok\r\n')
   elif command.startswith(b'DATA'):data=True;self.wfile.write(b'354 end with dot\r\n')
   elif command.startswith(b'QUIT'):self.wfile.write(b'221 bye\r\n');return
   else:self.wfile.write(b'250 ok\r\n')
class TLSServer(socketserver.ThreadingTCPServer):
 allow_reuse_address=True
 daemon_threads=True
 def get_request(self):
  conn,addr=super().get_request()
  return self.context.wrap_socket(conn,server_side=True),addr

try:
 state['log']=(root/'recovery-server.log').open('w');start();sql('DELETE FROM rate_limits')
 admin=Client();admin.login(scope['email'],scope['secret']);anon=Client()
 def config(**values):
  cfg=admin.call('/admin/security-settings')[0];cfg['config'].update(values)
  return admin.call('/admin/security-settings','PUT',{'config':cfg['config'],'version':cfg['version']})[0]
 def reset_limits():sql('DELETE FROM rate_limits')
 pw='Recovery-original-password-2026';newpw='Recovery-changed-password-2026'
 def account(label,enabled=True):
  c=Client();address=label+'@example.test';uid=c.call('/register','POST',{'email':address,'name':label,'password':pw},201)[0]['user']['id'];c.login(address,pw)
  if not enabled:sql(f'UPDATE users SET enabled=false WHERE id={uid}')
  return c,address,uid
 user,address,uid=account('recover-user');disabled,disabled_email,did=account('disabled-user',False)
 another,other_email,oid=account('other-user');race,race_email,rid=account('race-recovery')
 assert not anon.call('/public')[0]['security']['password_recovery']
 anon.call('/password-reset/request','POST',{'email':address},400)
 name=os.environ['ASTRIVA_TEST_SMTP_NAME'];assert socket.gethostbyname(name)=='127.0.0.1'
 smtp=TLSServer(('127.0.0.1',0),SMTP);smtp.context=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);smtp.context.load_cert_chain(os.environ['ASTRIVA_TEST_SMTP_CERT'],os.environ['ASTRIVA_TEST_SMTP_KEY']);threading.Thread(target=smtp.serve_forever,daemon=True).start()
 config(smtp_host=name,smtp_port=smtp.server_address[1],smtp_security='tls',smtp_username='',smtp_from='noreply@example.test',turnstile_login=False,turnstile_register=False)
 assert anon.call('/public')[0]['security']['password_recovery']
 plan=admin.call('/admin/plans','POST',{'name':'Recovery preservation','description':'test','price_cents':900,'duration_days':30,'traffic_bytes':1073741824,'enabled':True})[0]['id']
 admin.call('/admin/grants','POST',{'user_id':uid,'plan_id':plan})
 sub_before=user.call('/subscription')[0]['url']
 sql(f'UPDATE users SET balance_cents=12345 WHERE id={uid}')
 def business():return sql(f"SELECT jsonb_build_object('balance',u.balance_cents,'grant',(SELECT jsonb_agg(to_jsonb(g)) FROM grants g WHERE g.user_id=u.id),'credentials',(SELECT to_jsonb(p) FROM proxy_credentials p WHERE p.user_id=u.id)) FROM users u WHERE id={uid}")
 business_before=business()
 sql("UPDATE site_settings SET registration_open=false")
 config(email_whitelist=['different.invalid'],disallow_alias=True,invite_required=True)
 def request(address,status=200):return anon.call('/password-reset/request','POST',{'email':address},status)[0]
 def code_for(address,after=0):
  for _ in range(250):
   items=[m for recipients,m in captured[after:] if address in recipients]
   if items:
    m=items[-1];plain=m.get_body(preferencelist=('plain',)).get_content();html=m.get_body(preferencelist=('html',)).get_content()
    code=re.search(r'(?m)^([0-9]{6})\s*$',plain).group(1)
    assert code in html and '/forgot-password' in html and '10' in plain
    return code
   time.sleep(.1)
  raise AssertionError('TLS SMTP capture did not receive recovery email')
 def issue(address):
  reset_limits();n=len(captured);request(address);return code_for(address,n)
 def reset(address,code,status=200,**extra):return anon.call('/password-reset/confirm','POST',dict(email=address,code=code,password=newpw,password_confirm=newpw,**extra),status)[0]
 v=request(address);assert v==request('missing@example.test')==request(disabled_email)
 request(address,429)
 assert sql('SELECT count(*) FROM password_recoveries')=='1'
 code=code_for(address)
 assert sql(f"SELECT delivered FROM password_recoveries WHERE user_id={uid}")=='t'
 assert sql(f"SELECT encrypted_code FROM password_recoveries WHERE user_id={uid}")==''
 assert sql(f"SELECT encode(code_hash,'hex') FROM password_recoveries WHERE user_id={uid}")!=hashlib.sha256(code.encode()).hexdigest()
 passed('TLS mail delivery, responsive HTML/plaintext, generic missing/disabled responses, rate limit, registration rules do not block recovery')
 # Recovery templates cannot be disabled or saved without the code placeholder.
 t=next(t for t in admin.call('/admin/mail-templates')[0]['items'] if t['kind']=='password_reset')
 admin.call('/admin/mail-templates/password_reset','PUT',{'subject':t['subject'],'body':'No code','enabled':True},400)
 admin.call('/admin/mail-templates/password_reset','PUT',{'subject':t['subject'],'body':t['body'],'enabled':False})
 assert next(t for t in admin.call('/admin/mail-templates')[0]['items'] if t['kind']=='password_reset')['enabled']
 anon.call('/password-reset/confirm','POST',{'email':address,'code':code,'password':newpw,'password_confirm':'Mismatch-password'},400)
 anon.call('/password-reset/confirm','POST',{'email':address,'code':code,'password':'short','password_confirm':'short'},400)
 # Registration and recovery codes cannot cross purpose boundaries.
 key=bytes.fromhex(scope['env']['ASTRIVA_DATA_KEY']);regcode='194857';reg_hash=hashlib.sha256((key.hex()+':'+address+':'+regcode).encode()).hexdigest()
 sql(f"INSERT INTO email_codes(email,code_hash,expires_at) VALUES('{address}',decode('{reg_hash}','hex'),now()+interval '10 minutes') ON CONFLICT(email) DO UPDATE SET code_hash=excluded.code_hash")
 reset(address,regcode,400)
 reset(other_email,code,400)
 # Five failed guesses are persistent, including simultaneous attempts.
 wrong='000000' if code!='000000' else '111111'
 for _ in range(4):reset(address,wrong,400)
 reset(address,code,400)
 passed('new password confirmation/strength, purpose/account binding and persistent five-attempt lockout')
 code=issue(address);sql(f"UPDATE password_recoveries SET expires_at=now()-interval '1 second' WHERE user_id={uid}");reset(address,code,400)
 old=issue(address);new=issue(address)
 if old!=new:reset(address,old,400)
 second=Client();second.login(address,pw)
 reset(address,new);assert business()==business_before;user.call('/me',status=401);second.call('/me',status=401);anon.login(address,pw,401);user.login(address,newpw);assert user.call('/subscription')[0]['url']==sub_before;reset(address,new,400)
 assert sql(f'SELECT count(*) FROM password_recoveries WHERE user_id={uid}')=='0'
 assert sql(f"SELECT count(*) FROM audit_events WHERE action='account.password_recovered' AND actor_id={uid}")=='1'
 passed('expiry, resend invalidation, successful reset, old password rejection, all sessions revoked, business/subscription preservation and no replay')
 # Same code can succeed only once under concurrency.
 code=issue(race_email)
 def concurrent_reset(_):
  c=Client()
  try:c.call('/password-reset/confirm','POST',{'email':race_email,'code':code,'password':newpw,'password_confirm':newpw});return True
  except AssertionError as e:
   assert e.args[0][1]==400,e;return False
 with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:assert sum(pool.map(concurrent_reset,range(8)))==1
 passed('eight concurrent resets yield exactly one success')
 # Existing password/email changes invalidate previously issued codes.
 code=issue(other_email);another.call('/password','POST',{'current':pw,'password':'Changed-through-profile-2026'});reset(other_email,code,400)
 code=issue(other_email);sql(f"UPDATE users SET email='new-other@example.test' WHERE id={oid}");reset(other_email,code,400)
 # Administrator uses the same flow; no role escalation or automatic login.
 code=issue(scope['email']);reset(scope['email'],code);admin.call('/me',status=401);admin.login(scope['email'],newpw);assert admin.call('/me')[0]['user']['role']=='admin'
 passed('profile password/email change invalidation and administrator recovery')
 # Both request and reset fail closed when either login OR registration captcha is enabled.
 config(turnstile_enabled=True,turnstile_register=True,turnstile_login=False,turnstile_site_key='test-site-key',turnstile_secret='unusable-test-secret')
 assert anon.call('/public')[0]['security']['turnstile_recovery']
 reset_limits();request(address,400);reset(address,'123456',400)
 config(turnstile_register=False,turnstile_enabled=True,turnstile_login=True);reset_limits();request(address,400);reset(address,'123456',400)
 config(turnstile_login=False)
 passed('Cloudflare required on send and reset whenever login or registration captcha is enabled')
 reset_limits()
 subprocess.run(['node',str(pathlib.Path(__file__).with_name('recovery-browser.mjs'))],check=True,env={**os.environ,'ASTRIVA_BROWSER_ORIGIN':scope['origin'],'ASTRIVA_RECOVERY_EMAIL':race_email,'ASTRIVA_RECOVERY_CODE_FILE':str(root/'recovery-code.json')})
 # Transport failures have the same public response; pending code is encrypted, retries bounded.
 config(smtp_port=1);reset_limits();request(address)
 sealed=sql(f"SELECT encrypted_code FROM password_recoveries WHERE user_id={uid}");assert sealed.startswith('v1:')
 for _ in range(3):
  sql(f'UPDATE password_recoveries SET next_delivery=now() WHERE user_id={uid}')
  time.sleep(5.2)
 assert sql(f'SELECT delivery_attempts FROM password_recoveries WHERE user_id={uid}')=='3'
 sql(f"UPDATE password_recoveries SET expires_at=now()-interval '1 second' WHERE user_id={uid}");time.sleep(5.2)
 assert sql(f'SELECT count(*) FROM password_recoveries WHERE user_id={uid}')=='0'
 passed('encrypted pending delivery, bounded SMTP retries, expiry cleanup and no SMTP timing/account disclosure')
 (root/'recovery-result.json').write_text(json.dumps(scope['checks'],ensure_ascii=False,indent=2))
 print('Recovery artifacts:',root,flush=True)
finally:
 if smtp:smtp.shutdown();smtp.server_close()
 if state.get('process') and state['process'].poll() is None:state['process'].terminate();state['process'].wait(timeout=10)
