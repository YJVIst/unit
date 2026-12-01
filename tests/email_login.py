#!/usr/bin/env python3
"""Email sign-in, isolated *_test DB and reserved-recipient TLS SMTP capture only."""
import runpy,pathlib,json,time,os,socket,socketserver,ssl,threading,email,email.policy,concurrent.futures,re,hashlib,subprocess
base=runpy.run_path(str(pathlib.Path(__file__).with_name('auto_renewal.py')))
for key in ['sql','Client','state','start','root','scope','savecfg','edit','origin','passed']:globals()[key]=base[key]
source=pathlib.Path(__file__).with_name('tickets_mail.py').read_text();exec(source[source.index('captured=[];smtp=None'):source.index('\ntry:\n state[')])
_handle=SMTP.handle
def safe_handle(self):
 try:_handle(self)
 except (BrokenPipeError,ConnectionResetError,ssl.SSLEOFError):pass
SMTP.handle=safe_handle
codefile=root/'email-login-code.json';stop_capture=threading.Event()
def watch():
 seen=0
 while not stop_capture.wait(.05):
  for recipients,m in captured[seen:]:
   seen+=1
   if '邮箱登录验证码' not in str(m['Subject']):continue
   plain=m.get_body(preferencelist=('plain',)).get_content();match=re.search(r'(?m)^([0-9]{6})\s*$',plain)
   if match:
    tmp=codefile.with_suffix('.next');tmp.write_text(json.dumps({'email':recipients[0],'code':match.group(1),'sequence':seen}));tmp.chmod(0o600);tmp.replace(codefile)
try:
 state['log']=(root/'email-login-server.log').open('w');start();sql('DELETE FROM rate_limits');a=Client();a.login(scope['email'],scope['secret']);savecfg(a,smtp_host='',email_verification=False,invite_required=False,email_whitelist=[],disallow_alias=False,turnstile_enabled=False,image_captcha_enabled=False)
 c=Client();pw='Email-login-test-password-2026';address='email-login@example.test';uid=c.call('/register','POST',{'email':address,'name':'邮箱登录测试','password':pw},201)[0]['user']['id'];c.login(address,pw);anon=Client()
 assert anon.call('/public')[0]['security']['email_login'] is False
 anon.call('/login/email/request','POST',{'email':address},400);anon.call('/login/email/confirm','POST',{'email':address,'code':'123456'},400)
 name=os.environ['ASTRIVA_TEST_SMTP_NAME'];assert socket.gethostbyname(name)=='127.0.0.1';smtp=TLSServer(('127.0.0.1',0),SMTP);smtp.context=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);smtp.context.load_cert_chain(os.environ['ASTRIVA_TEST_SMTP_CERT'],os.environ['ASTRIVA_TEST_SMTP_KEY']);threading.Thread(target=smtp.serve_forever,daemon=True).start();threading.Thread(target=watch,daemon=True).start();savecfg(a,smtp_host=name,smtp_port=smtp.server_address[1],smtp_security='tls',smtp_username='',smtp_from='noreply@example.test')
 assert anon.call('/public')[0]['security']['email_login']
 def clear():sql('DELETE FROM rate_limits')
 def request(addr=address,status=200,**extra):return anon.call('/login/email/request','POST',{'email':addr}|extra,status)[0]
 def code_for(addr,after=0):
  for _ in range(250):
   msgs=[m for recipients,m in captured[after:] if addr in recipients and '邮箱登录验证码' in str(m['Subject'])]
   if msgs:
    m=msgs[-1];plain=m.get_body(preferencelist=('plain',)).get_content();html=m.get_body(preferencelist=('html',)).get_content();code=re.search(r'(?m)^([0-9]{6})\s*$',plain).group(1);assert code in html and '/login' in html;return code
   time.sleep(.1)
  raise AssertionError('Missing TLS login-code mail')
 def issue(addr=address):clear();n=len(captured);request(addr);return code_for(addr,n)
 def confirm(code,addr=address,status=200,client=None,**extra):return (client or Client()).call('/login/email/confirm','POST',{'email':addr,'code':code}|extra,status)
 disabled=Client();did=disabled.call('/register','POST',{'email':'login-disabled@example.test','name':'停用账户','password':pw},201)[0]['user']['id'];sql(f'UPDATE users SET enabled=false WHERE id={did}')
 clear();v=request();assert v==request('missing@example.test')==request('login-disabled@example.test');request(status=429);code=code_for(address);assert sql(f"SELECT count(*) FROM email_logins WHERE user_id={uid}")=='1'
 old=c.call('/me')[0];authenticated=Client();r,headers=confirm(code,client=authenticated);assert r['user']['id']==uid and r['user']['role']=='user' and r['csrf'];assert 'HttpOnly' in headers.get('Set-Cookie','') and 'SameSite=Strict' in headers.get('Set-Cookie','');authenticated.csrf=r['csrf'];authenticated.call('/profile','PATCH',{'name':'邮箱登录测试'});confirm(code,status=400);assert c.call('/me')[0]['user']['id']==old['user']['id'];c.login(address,pw)
 assert sql(f"SELECT count(*) FROM audit_events WHERE actor_id={uid} AND action='account.login_email'")=='1'
 passed('real TLS login code, HTML/plaintext, generic missing/disabled responses, send rate limit, shared session/CSRF/cookie behavior, one use and password compatibility')
 t=next(t for t in a.call('/admin/mail-templates')[0]['items'] if t['kind']=='email_login');a.call('/admin/mail-templates/email_login','PUT',{'subject':t['subject'],'body':'missing','enabled':True},400);a.call('/admin/mail-templates/email_login','PUT',{'subject':t['subject'],'body':t['body'],'enabled':False});assert next(t for t in a.call('/admin/mail-templates')[0]['items'] if t['kind']=='email_login')['enabled']
 # Existing users can log in while registration is closed or its email rules have changed.
 sql('UPDATE site_settings SET registration_open=false');savecfg(a,email_whitelist=['different.invalid'],invite_required=True,disallow_alias=True);code=issue();confirm(code);sql('UPDATE site_settings SET registration_open=true');savecfg(a,email_whitelist=[],invite_required=False,disallow_alias=False)
 code=issue();wrong='000000' if code!='000000' else '111111'
 for _ in range(5):confirm(wrong,status=400)
 confirm(code,status=400)
 code=issue();sql(f"UPDATE email_logins SET expires_at=now()-interval '1 second' WHERE user_id={uid}");confirm(code,status=400)
 old_code=issue();new_code=issue()
 if old_code!=new_code:confirm(old_code,status=400)
 confirm(new_code,addr='missing@example.test',status=400);confirm(new_code)
 passed('critical template enforcement, independence from registration policy, persistent five-guess lockout, expiry, resend invalidation and account binding')
 # Codes from registration/recovery/change-email are a different purpose namespace.
 clear();n=len(captured);anon.call('/password-reset/request','POST',{'email':address})
 for _ in range(250):
  msgs=[m for recipients,m in captured[n:] if address in recipients and '找回密码验证码' in str(m['Subject'])]
  if msgs:break
  time.sleep(.1)
 assert msgs;resetcode=re.search(r'(?m)^([0-9]{6})\s*$',msgs[-1].get_body(preferencelist=('plain',)).get_content()).group(1);confirm(resetcode,status=400)
 code=issue();anon.call('/password-reset/confirm','POST',{'email':address,'code':code,'password':pw,'password_confirm':pw},400)
 key=state['env']['ASTRIVA_DATA_KEY'];regcode='194857';reg_hash=hashlib.sha256((key+':'+address+':'+regcode).encode()).hexdigest();sql(f"INSERT INTO email_codes(email,code_hash,expires_at) VALUES('{address}',decode('{reg_hash}','hex'),now()+interval '10 minutes') ON CONFLICT(email) DO UPDATE SET code_hash=excluded.code_hash");confirm(regcode,status=400)
 # Eight simultaneous confirmations create one session only.
 code=issue()
 def race(_):
  try:confirm(code);return 1
  except AssertionError as e:assert e.args[0][1]==400,e;return 0
 with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:assert sum(pool.map(race,range(8)))==1
 passed('recovery/registration/login purpose separation and eight concurrent confirmations allow exactly one login')
 code=issue();newpw='Email-login-changed-password-2026';c.call('/password','POST',{'current':pw,'password':newpw});confirm(code,status=400);c.login(address,newpw)
 code=issue();sql(f"UPDATE users SET email='changed-login@example.test' WHERE id={uid}");confirm(code,status=400);confirm(code,addr='changed-login@example.test',status=400);sql(f"UPDATE users SET email='{address}' WHERE id={uid}")
 code=issue();sql(f'UPDATE users SET enabled=false WHERE id={uid}');confirm(code,status=400);sql(f'UPDATE users SET enabled=true WHERE id={uid}')
 code=issue(scope['email']);r,_=confirm(code,addr=scope['email']);assert r['user']['role']=='admin'
 passed('password/email/disabled-account invalidation and administrator sign-in preserves role without privilege escalation')
 savecfg(a,image_captcha_enabled=True);clear();request(status=400);confirm('123456',status=400)
 def proof():
  p=anon.call('/captcha/image?action=login')[0];hash=hashlib.sha256((key+':image:'+p['id']+':123456').encode()).hexdigest();sql(f"UPDATE image_captchas SET answer_hash=decode('{hash}','hex') WHERE id='{p['id']}'");return {'id':p['id'],'answer':'123456'}
 clear();n=len(captured);request(image_captcha=proof());code=code_for(address,n);confirm(code,status=400);confirm(code,image_captcha=proof())
 savecfg(a,image_captcha_enabled=False,turnstile_enabled=True,turnstile_login=True,turnstile_site_key='fixture-site-key',turnstile_secret='fixture-invalid-secret');clear();request(status=400);confirm('123456',status=400);savecfg(a,turnstile_enabled=False)
 passed('image captcha enforced independently on send and sign-in; fresh proofs work; Cloudflare login policy fails closed on both endpoints')
 # SMTP faults keep only encrypted pending codes and never expose account existence.
 savecfg(a,smtp_port=1);clear();request();assert sql(f"SELECT encrypted_code FROM email_logins WHERE user_id={uid}").startswith('v1:')
 for _ in range(3):sql(f"UPDATE email_logins SET next_delivery=now() WHERE user_id={uid}");time.sleep(5.2)
 assert sql(f"SELECT delivery_attempts FROM email_logins WHERE user_id={uid}")=='3'
 sql(f"UPDATE email_logins SET expires_at=now()-interval '1 second' WHERE user_id={uid}");time.sleep(5.2);assert sql(f"SELECT count(*) FROM email_logins WHERE user_id={uid}")=='0';savecfg(a,smtp_port=smtp.server_address[1]);clear()
 passed('encrypted code storage, bounded asynchronous SMTP retries and expired-code cleanup')
 fixture=root/'email-login-browser.json';fixture.write_text(json.dumps({'origin':origin,'email':address,'password':newpw,'output':str(root),'codefile':str(codefile),'test_env':os.environ['ASTRIVA_TEST_ENV']}));fixture.chmod(0o600)
 subprocess.run(['node',str(pathlib.Path(__file__).with_name('email-login-browser.mjs')),str(fixture)],check=True,env=os.environ)
 print('Email login artifacts:',root,flush=True)
finally:
 stop_capture.set()
 if state.get('process') and state['process'].poll() is None:state['process'].terminate();state['process'].wait(timeout=10)
 if smtp:smtp.shutdown();smtp.server_close()
