#!/usr/bin/env python3
"""Real PostgreSQL regression for account settings, registration gates and money invariants.
Inherits the dedicated *_test database guard and identity/network suites.
"""
from enrollment import renew
import runpy,pathlib,json,uuid,concurrent.futures,hashlib,os,urllib.request,urllib.error,re,subprocess
n=runpy.run_path(str(pathlib.Path(__file__).with_name('network.py')));scope=n['scope'];start=n['start'];state=n['state'];root=n['root'];sql=n['sql'];Client=n['Client'];passed=n['passed'];origin=n['origin']
def edit(admin,uid,**updates):
 u=admin.call('/admin/users/'+str(uid))[0];g=u['grant'];b=dict(name=u['name'],email=u['email'],password='',inviter_email=u['inviter_email'] or '',balance_cents=u['balance_cents'],enabled=u['enabled'],role=u['role'],device_limit=u['device_limit'],commission_bps=u.get('commission_bps'),plan_id=g['plan_id'] if g else None,quota_bytes=g['quota_bytes'] if g else None,used_bytes=None,expires_at=g['expires_at'] if g else None,version=u['edit_version']);b.update(updates);return b
def savecfg(admin,**changes):
 v=admin.call('/admin/security-settings')[0];v['config'].update(changes);return admin.call('/admin/security-settings','PUT',{'config':v['config'],'version':v['version']})[0]
try:
 state['log']=(root/'commerce-server.log').open('w');start();sql('DELETE FROM rate_limits; UPDATE site_settings SET registration_open=true;');a=Client();a.login(scope['email'],scope['secret']);u=Client();u.login('user@example.test',scope['newpw']);uid=u.call('/me')[0]['user']['id'];anon=Client()
 for p in ['/admin/orders','/admin/security-settings','/admin/users/1']:u.call(p,status=403)
 settings=savecfg(a,invite_code_limit=2,commission_bps=1000,invite_required=True,email_whitelist=['example.test'])
 u.call('/invitations','POST',{'count':3},400);u.call('/invitations','POST',{'count':2});code=u.call('/invitations')[0]['codes'][0]['code']
 body=dict(email='buyer@example.test',name='订单用户',password='Buyer-password-2026',invite_code=code)
 anon.call('/register','POST',body|{'email':'buyer@forbidden.test'},400);anon.call('/register','POST',body|{'invite_code':''},400)
 buyer=Client();bid=buyer.call('/register','POST',body,201)[0]['user']['id'];buyer.login(body['email'],body['password']);anon.call('/register','POST',body|{'email':'duplicate-invite@example.test'},400)
 detail=a.call('/admin/users/'+str(bid))[0];assert detail['inviter_email']=='user@example.test';assert 'password_hash' not in json.dumps(detail)
 passed('admin boundaries, invitation limits, mandatory invites, one-use codes and exact-domain registration whitelist')
 # Codes are seeded directly in the isolated database, never bypassing production validation.
 savecfg(a,email_verification=True,smtp_host='smtp.example.test',smtp_from='sender@example.test')
 code2=next(v['code'] for v in u.call('/invitations')[0]['codes'] if not v['used']);mail='verified@example.test';otp='682395';key=bytes.fromhex(state['env']['ASTRIVA_DATA_KEY']);hashed=hashlib.sha256((key.hex()+':'+mail+':'+otp).encode()).hexdigest();sql(f"INSERT INTO email_codes(email,code_hash,expires_at) VALUES('{mail}',decode('{hashed}','hex'),now()+interval '10 minutes')")
 b=dict(email=mail,name='邮箱验证',password='Verify-password-2026',invite_code=code2,email_code='000000');anon.call('/register','POST',b,400);b['email_code']=otp;verified=Client();vid=verified.call('/register','POST',b,201)[0]['user']['id'];verified.login(b['email'],b['password']);assert sql("SELECT count(*) FROM email_codes WHERE email='verified@example.test'")=='0'
 savecfg(a,email_verification=False,invite_required=False,email_whitelist=[])
 passed('email verification rejects incorrect codes and atomically consumes a valid code with its invitation')
 # Secrets are encrypted at rest and never returned; configured Turnstile fails closed without a token.
 cfg=savecfg(a,turnstile_site_key='test-site-key',turnstile_secret='private-turnstile-value',turnstile_enabled=True,turnstile_login=True)
 assert cfg['config']['turnstile_secret']=='' and cfg['has_turnstile_secret'];assert sql("SELECT config->>'turnstile_secret' FROM security_settings").startswith('v1:');anon.call('/login','POST',{'email':body['email'],'password':body['password']},400)
 public=anon.call('/public')[0];assert 'private-turnstile' not in json.dumps(public);savecfg(a,turnstile_login=False)
 passed('Turnstile required-token enforcement and encrypted, redacted security secrets')
 # Last administrator and stale form protections.
 own=a.call('/me')[0]['user']['id'];a.call('/admin/users/'+str(own),'PUT',edit(a,own,role='user'),400)
 stale=edit(a,bid,balance_cents=10000);a.call('/admin/users/'+str(bid),'PUT',stale);a.call('/admin/users/'+str(bid),'PUT',stale,400)
 a.call('/admin/users/'+str(uid),'PUT',edit(a,uid,inviter_email=body['email']),400)
 assert buyer.call('/wallet')[0]['balance_cents']==10000
 passed('last-admin protection, invitation-cycle rejection, version conflicts and auditable balance adjustment')
 plan=dict(name='商业测试套餐',description='prices',price_cents=0,duration_days=30,traffic_bytes=1073741824,enabled=True,device_limit=1,prices={'monthly':1000,'quarterly':2700,'yearly':None,'reset':200})
 pid=a.call('/admin/plans','POST',plan)[0]['id'];buyer.call('/orders','POST',dict(plan_id=pid,cycle='yearly',idempotency=str(uuid.uuid4())),400)
 key=str(uuid.uuid4());order=buyer.call('/orders','POST',dict(plan_id=pid,cycle='monthly',idempotency=key))[0];assert order['commission_cents']==100
 again=buyer.call('/orders','POST',dict(plan_id=pid,cycle='monthly',idempotency=key))[0];assert again['id']==order['id']
 with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:list(pool.map(lambda _:buyer.call('/orders/'+str(order['id'])+'/pay','POST',{}),range(2)))
 assert buyer.call('/wallet')[0]['balance_cents']==9000;assert u.call('/wallet')[0]['balance_cents']==100;assert sql(f"SELECT count(*) FROM balance_ledger WHERE order_id={order['id']}")=='2';g=buyer.call('/subscription')[0]['grant'];assert g['plan_id']==pid
 u.call('/orders/'+str(order['id'])+'/pay','POST',{},400);buyer.call('/orders/'+str(order['id'])+'/cancel','POST',{},400)
 assert a.call('/admin/orders')[0]['items'][0]['commission_status']=='credited'
 # Reset creates a new accounting grant; old reports cannot consume the reset allocation.
 reset=buyer.call('/orders','POST',dict(plan_id=pid,cycle='reset',idempotency=str(uuid.uuid4())))[0];buyer.call('/orders/'+str(reset['id'])+'/pay','POST',{});newg=buyer.call('/subscription')[0]['grant'];assert newg['id']!=g['id'] and newg['expires_at']==g['expires_at'];assert reset['commission_cents']==0
 pending=buyer.call('/orders','POST',dict(plan_id=pid,cycle='quarterly',idempotency=str(uuid.uuid4())))[0];buyer.call('/orders/'+str(pending['id'])+'/cancel','POST',{});buyer.call('/orders/'+str(pending['id'])+'/pay','POST',{},400)
 passed('nullable prices, idempotent/concurrent payment, exact balance debit, single commission credit, cancellation and quota reset')
 # Both assigned servers use the controller to admit the same user/IP globally.
 headers=[];nodes=[]
 for i,sid in enumerate(n['servers'][:2]):
  token=renew(a,sid)['token'];headers.append({'Authorization':'Bearer '+token});nodes.append(a.call('/admin/nodes','POST',n['node'](sid,pid,'设备节点'+str(i),20500))[0]['id'])
 def admission(index,ip):return a.call('/agent/device-admit','POST',{'grant_id':newg['id'],'ip':ip},headers=headers[index])[0]['allowed']
 assert admission(0,'198.51.100.1');assert admission(1,'198.51.100.1');assert not admission(1,'198.51.100.2')
 details=a.call('/admin/users/'+str(bid))[0];assert details['online_devices']==1
 sub=buyer.call('/subscription')[0];assert all(set(x)=={'id','name','online','protocol','multiplier'} for x in sub['nodes'])
 order_ids=[x['id'] for x in a.call('/admin/nodes')[0]['items']];a.call('/admin/nodes/order','POST',{'ids':order_ids[::-1]});assert [x['id'] for x in buyer.call('/subscription')[0]['nodes']]==nodes[::-1]
 a.call('/admin/nodes/order','POST',{'ids':[nodes[0],nodes[0]]},400)
 passed('global device-IP admission across two servers, private member node metadata and persistent subscription ordering')
 # User role/password/plan adjustments operate through one admin form.
 a.call('/admin/users/'+str(bid),'PUT',edit(a,bid,name='已调整用户',device_limit=2,used_bytes=12345,role='admin',password='Changed-buyer-password-2026'));buyer.call('/me',status=401);buyer.login(body['email'],'Changed-buyer-password-2026');assert buyer.call('/me')[0]['user']['role']=='admin';assert buyer.call('/subscription')[0]['grant']['download']==12345;assert admission(1,'198.51.100.2')
 a.call('/admin/users/'+str(bid),'PUT',edit(a,bid,role='user',enabled=False));buyer.call('/me',status=401);assert not admission(0,'198.51.100.1')
 passed('full user editing, role changes, password/session revocation, usage override and account/device authorization')
 # Short-lived installation capability is invalidated when agent credentials rotate.
 sid=n['servers'][0];command=a.call('/admin/servers/'+str(sid)+'/install-command','POST',{})[0]['command'];install_url=re.search(r"'(https?://[^']+/install.sh)'",command).group(1)
 script=urllib.request.urlopen(install_url).read();assert b'umask 077' in script and b'SHA256SUMS' in script and b'/var/lib/astriva-agent' in script;assert subprocess.run(['sh','-n'],input=script,capture_output=True).returncode==0
 renew(a,sid)
 try:urllib.request.urlopen(install_url);raise AssertionError('Revoked install URL accepted')
 except urllib.error.HTTPError as e:assert e.code==400
 passed('manual command shell syntax, standard paths, checksum checks and revoked-ticket rejection')
 smtp_file=os.environ.get('ASTRIVA_TEST_SMTP_FILE')
 if smtp_file:
  smtp=json.loads(pathlib.Path(smtp_file).read_text());savecfg(a,**smtp,email_verification=True,invite_required=False,email_whitelist=[]);a.call('/admin/smtp-test','POST',{'recipient':smtp['smtp_from']});result=anon.call('/register/email-code','POST',{'email':smtp['smtp_from']})[0];assert result=={'ok':True};savecfg(a,email_verification=False)
  passed('actual SMTP TLS authentication and registration-code acceptance by the supplied mail server')
 print('Commerce artifacts:',root)
finally:
 process=state['process']
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
