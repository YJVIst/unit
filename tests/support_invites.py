#!/usr/bin/env python3
"""Focused real PostgreSQL/HTTP regression; refuses non-test databases. Optional browser checks."""
import os,sys,json,time,pathlib,tempfile,subprocess,urllib.request,urllib.error,urllib.parse,http.cookiejar,concurrent.futures,uuid,hashlib
binary=str(pathlib.Path(sys.argv[1]).resolve());env=os.environ.copy()
if env.get('ASTRIVA_TEST_ENV'):env.update(dict(l.split('=',1) for l in pathlib.Path(env['ASTRIVA_TEST_ENV']).read_text().splitlines() if l and not l.startswith('#')))
dsn=urllib.parse.urlsplit(env['DATABASE_URL']);assert dsn.path.endswith('_test') and dsn.hostname in ['127.0.0.1','localhost'],'Isolated local test DB required'
root=pathlib.Path(tempfile.mkdtemp(prefix='astriva-support-invites-'));root.chmod(0o700)
origin='http://127.0.0.1:18229';env.update(ASTRIVA_ORIGIN=origin,ASTRIVA_LISTEN='127.0.0.1:18229',ASTRIVA_ALLOW_HTTP='true')
pg={**env,'PGPASSWORD':urllib.parse.unquote(dsn.password)}
def sql(q):
 p=subprocess.run(['psql','-h',dsn.hostname,'-p',str(dsn.port or 5432),'-U',urllib.parse.unquote(dsn.username),'-d',dsn.path[1:],'-X','-q','-At','-v','ON_ERROR_STOP=1'],input=q,text=True,capture_output=True,env=pg);assert p.returncode==0,p.stderr;return p.stdout.strip()
def callraw(path,body=None,headers=None,method=None):
 req=urllib.request.Request(origin+path,data=None if body is None else json.dumps(body).encode(),headers=headers or {},method=method)
 try:return urllib.request.urlopen(req,timeout=20)
 except urllib.error.HTTPError as e:return e
class Client:
 def __init__(self):self.jar=http.cookiejar.CookieJar();self.op=urllib.request.build_opener(urllib.request.HTTPCookieProcessor(self.jar));self.csrf=''
 def call(self,path,method='GET',body=None,status=200):
  h={'Content-Type':'application/json','Origin':origin,'X-Requested-With':'Astriva','X-CSRF-Token':self.csrf}
  req=urllib.request.Request(origin+'/api'+path,data=None if body is None else json.dumps(body).encode(),headers=h,method=method)
  try:r=self.op.open(req,timeout=30)
  except urllib.error.HTTPError as e:r=e
  raw=r.read();assert r.status==status,(path,r.status,raw[:250]);v=json.loads(raw) if raw else {}
  if 'csrf' in v:self.csrf=v['csrf']
  return v
 def login(self,email):return self.call('/login','POST',{'email':email,'password':pw})
pw='Support-invites-test-2026';email='admin@example.test';checks=[];process=None

def passed(s):checks.append(s);print('PASS',s,flush=True)
def savecfg(**changes):
 v=admin.call('/admin/security-settings');v['config'].update(changes);return admin.call('/admin/security-settings','PUT',{'config':v['config'],'version':v['version']})
def edit(uid,**changes):
 u=admin.call('/admin/users/'+str(uid));assert not u['grant'];b={k:u[k] for k in ['name','email','balance_cents','enabled','role','device_limit']};b.update(password='',inviter_email=u['inviter_email'] or '',commission_bps=u.get('commission_bps'),plan_id=None,quota_bytes=None,used_bytes=None,expires_at=None,version=u['edit_version']);b.update(changes);return b

def reg(address,code='',status=201):
 return Client().call('/register','POST',{'name':'注册测试','email':address,'password':pw,'password_confirm':pw,'invite_code':code},status)
try:
 sql('DROP SCHEMA public CASCADE; CREATE SCHEMA public;')
 # With an older binary this is a genuine migration from schema 51, including consumed codes.
 old=env.get('ASTRIVA_UPGRADE_FROM',binary)
 subprocess.run([old,'init-admin','--email',email,'--password-stdin','--credentials',str(root/'admin.txt')],input=(pw+'\n').encode(),env=env,check=True,capture_output=True)
 admin_id=int(sql("SELECT id FROM users WHERE role='admin'"))
 sql("INSERT INTO users(email,name,password_hash) SELECT 'legacy@example.test','旧用户',password_hash FROM users WHERE role='admin'; INSERT INTO invite_codes(code,owner_id,used_by,used_at) SELECT 'legacy-code',a.id,u.id,now() FROM users a,users u WHERE a.role='admin' AND u.email='legacy@example.test';")
 log=(root/'server.log').open('w');process=subprocess.Popen([binary,'serve','--listen','127.0.0.1:18229','--origin',origin],env=env,stdout=log,stderr=log)
 for _ in range(100):
  try:
   if callraw('/api/health').status==200:break
  except Exception:pass
  assert process.poll() is None,'Server exited: '+str(root/'server.log');time.sleep(.2)
 else:raise AssertionError('Startup timeout')
 admin=Client();admin.login(email);anon=Client()
 cfg=admin.call('/admin/security-settings');assert cfg['config']['invite_reusable'] is False
 if old!=binary:assert sql("SELECT use_count FROM invite_codes WHERE code='legacy-code'")=='1'
 passed('schema upgrade preserves consumed invitation and defaults to one-use mode')
 savecfg(invite_required=False,email_verification=False,email_whitelist=[],turnstile_login=False,turnstile_register=False,image_captcha_enabled=False,invite_code_limit=2)
 owner_id=reg('owner@example.test')['user']['id'];owner=Client();owner.login('owner@example.test')
 staff_id=reg('support@example.test')['user']['id'];staff=Client();staff.login('support@example.test')
 target_id=reg('customer@example.test')['user']['id'];customer=Client();customer.login('customer@example.test')
 for p in ['/support/overview','/support/users','/support/tickets','/support/users/'+str(target_id),'/support/tickets/1']:
  anon.call(p,status=401);customer.call(p,status=403)
 admin.call('/admin/users/'+str(staff_id),'PUT',edit(staff_id,role='support'));staff.call('/me',status=401);staff.login('support@example.test');assert staff.call('/me')['user']['role']=='support'
 # Explicit field allowlists, literal search and staff account isolation.
 listing=staff.call('/support/users');assert all(u['id'] not in [admin_id,staff_id] for u in listing['items'])
 assert staff.call('/support/users?q='+urllib.parse.quote("' OR 1=1 --"))['total']==0
 staff.call('/support/users/'+str(admin_id),status=400);staff.call('/support/users/'+str(staff_id),status=400)
 detail=staff.call('/support/users/'+str(target_id));assert set(detail['user'])=={'id','email','name','enabled','subscription_frozen','created_at','grant'}
 for p in ['/admin/stats','/admin/users','/admin/users/'+str(target_id),'/admin/security-settings','/admin/servers','/admin/nodes','/admin/orders','/admin/maintenance','/admin/doh/firewall','/admin/subscription-access']:
  staff.call(p,status=403)
 staff.call('/admin/users/'+str(staff_id),'PUT',edit(staff_id,role='admin'),403)
 staff.call('/admin/users/'+str(target_id),'DELETE',{'version':edit(target_id)['version']},403)
 staff.call('/support/tickets/0','POST',{'body':'cannot create'},400)
 passed('customer/support/admin API matrix, no privilege escalation, read-only customer scope and injection-safe search')
 # Exercise populated read-only plan/order data, including non-expiring traffic packages.
 plan_id=int(sql("INSERT INTO plans(name,duration_days,traffic_bytes) VALUES('客服验收套餐',30,1073741824) RETURNING id"))
 sql(f"INSERT INTO grants(user_id,plan_id,quota_bytes,upload,download,expires_at) VALUES({target_id},{plan_id},1073741824,1024,2048,now()+interval '30 days'); INSERT INTO orders(number,user_id,plan_id,plan_name,kind,cycle,amount_cents,status,quota_bytes,months,idempotency,fee_cents) VALUES('20261106000001',{target_id},{plan_id},'客服验收套餐','new','monthly',1000,'paid',1073741824,1,gen_random_uuid(),20)")
 detail=staff.call('/support/users/'+str(target_id));assert detail['user']['grant']['upload']==1024 and detail['orders'][0]['fee_cents']==20
 assert set(detail['orders'][0])=={'id','number','plan_name','kind','cycle','amount_cents','fee_cents','status','created_at','paid_at'}
 sql(f"UPDATE grants SET one_time=true,expires_at='9999-12-31 00:00:00+00' WHERE user_id={target_id}")
 one=staff.call('/support/users/'+str(target_id))['user']['grant'];assert one['one_time'] and one['expires_at'] is None
 passed('read-only plan traffic/order summaries expose explicit fields and preserve one-time package semantics')
 # Match only the current subscription digest. Rotation uses the real administrative API.
 alias='https://support-links.example.test'
 sql(f"INSERT INTO site_domains(origin,enabled,dns_ok,https_ok) VALUES('{alias}',true,true,true)")
 def seed_subscription(uid):
  token=uuid.uuid4().hex+uuid.uuid4().hex
  digest=hashlib.sha256(token.encode()).hexdigest()
  sql(f"INSERT INTO proxy_credentials(user_id,token,password,token_hash) VALUES({uid},'fixture','fixture',decode('{digest}','hex'))")
  return origin+'/subscribe/'+token
 oldurl=seed_subscription(target_id)
 staffurl=seed_subscription(staff_id)
 def lookup(client,scope,query,filters='',status=200):
  return client.call('/'+scope+'/users/search'+filters,'POST',{'q':query},status)
 for client,scope in [(admin,'admin'),(staff,'support')]:
  for link in [oldurl,oldurl.replace(origin,alias)+'?format=v2rayng',oldurl+'?format=clash']:
   result=lookup(client,scope,link)
   assert result['total']==1 and [u['id'] for u in result['items']]==[target_id]
   assert oldurl.rsplit('/',1)[1] not in json.dumps(result)
  lookup(client,scope,oldurl.replace(origin,'https://elsewhere.invalid'),status=400)
  lookup(client,scope,oldurl[:-1],status=400)
  csrf=client.csrf;client.csrf='';lookup(client,scope,oldurl,status=403);client.csrf=csrf
  lookup(anon,scope,oldurl,status=401);lookup(customer,scope,oldurl,status=403)
 assert lookup(staff,'support',staffurl)['total']==0 and lookup(admin,'admin',staffurl)['total']==1
 lookup(staff,'admin',oldurl,status=403)
 assert lookup(admin,'admin',oldurl,'?status=disabled')['total']==0
 sql(f"UPDATE users SET enabled=false WHERE id={target_id}")
 assert lookup(admin,'admin',oldurl,'?status=disabled')['items'][0]['id']==target_id
 sql(f"UPDATE users SET enabled=true WHERE id={target_id}")
 sql(f"UPDATE site_domains SET enabled=false WHERE origin='{alias}'")
 lookup(staff,'support',oldurl.replace(origin,alias),status=400)
 assert lookup(admin,'admin',oldurl,'?plan_id='+str(plan_id))['total']==1
 assert lookup(admin,'admin',oldurl,'?plan_id=0')['total']==0
 assert lookup(staff,'support','customer@example.test')['total']==1
 version=admin.call(f'/admin/users/{target_id}')['edit_version']
 current_url=admin.call(f'/admin/users/{target_id}/rotate','POST',{'version':version})['url']
 for client,scope in [(admin,'admin'),(staff,'support')]:
  assert lookup(client,scope,oldurl)['total']==0 and lookup(client,scope,current_url)['total']==1
 assert all(url.rsplit('/',1)[1] not in (root/'server.log').read_text() for url in [oldurl,current_url,staffurl])
 passed('POST-only subscription link lookup, canonical and bound origins, exact generation, filters, CSRF and support role boundaries')

 # Invitation one-time race, reusable race, switching back, generation quota and rollback.
 owner.call('/invitations','POST',{'count':1});code=owner.call('/invitations')['codes'][0]['code'];savecfg(invite_required=True)
 sql('DELETE FROM rate_limits')
 def attempt(i,token):
  try:reg(f'race-{i}@example.test',token);return 201
  except AssertionError as e:
   assert e.args[0][1] in [400,409],e;return e.args[0][1]
 with concurrent.futures.ThreadPoolExecutor(2) as pool:statuses=list(pool.map(lambda i:attempt(i,code),range(2)))
 assert statuses.count(201)==1 and sql("SELECT use_count FROM invite_codes WHERE code='"+code+"'")=='1'
 savecfg(invite_reusable=True);sql('DELETE FROM rate_limits')
 with concurrent.futures.ThreadPoolExecutor(4) as pool:statuses=list(pool.map(lambda i:attempt(i,code),range(2,6)))
 assert statuses==[201]*4 and sql("SELECT use_count FROM invite_codes WHERE code='"+code+"'")=='5'
 assert sql(f"SELECT count(*) FROM users WHERE inviter_id={owner_id}")=='5'
 codes=owner.call('/invitations');assert codes['reusable'] and not codes['codes'][0]['used'];owner.call('/invitations','POST',{'count':1});owner.call('/invitations','POST',{'count':1},400)
 reg('legacy-reused@example.test','legacy-code');assert sql("SELECT use_count FROM invite_codes WHERE code='legacy-code'")==('2' if old!=binary else '1')
 reg('owner@example.test',code,409);assert sql("SELECT use_count FROM invite_codes WHERE code='"+code+"'")=='5'
 savecfg(invite_reusable=False);reg('disabled-reuse@example.test',code,400)
 assert next(c for c in owner.call('/invitations')['codes'] if c['code']==code)['used']
 savecfg(invite_reusable=True);admin.call('/admin/users/'+str(owner_id),'PUT',edit(owner_id,enabled=False));reg('disabled-owner@example.test',code,400);admin.call('/admin/users/'+str(owner_id),'PUT',edit(owner_id,enabled=True))
 passed('single-use and reusable concurrent registration, accurate use counts, legacy reuse, inviter attribution, quota and rollback')
 # Email preflight must apply the same reusable policy and keep the cooldown.
 sql('DELETE FROM rate_limits');savecfg(email_verification=True,smtp_host='127.0.0.1',smtp_port=1,smtp_from='noreply@example.test')
 anon.call('/register/email-code','POST',{'email':'verify@example.test','invite_code':code})
 anon.call('/register/email-code','POST',{'email':'verify@example.test','invite_code':code},429)
 savecfg(invite_reusable=False);anon.call('/register/email-code','POST',{'email':'verify2@example.test','invite_code':code},400)
 savecfg(invite_reusable=True,email_verification=False,invite_required=False)
 passed('email-code invitation validation follows reusable switch and keeps 60-second send limit')
 # Normal support ticket and staff/withdrawal isolation.
 tid=customer.call('/tickets/0','POST',{'subject':'客服测试','body':'原始问题 <script>unsafe</script>','priority':2})['id']
 sql(f"INSERT INTO tickets(user_id,subject) VALUES({admin_id},'管理员私人工单'),({staff_id},'员工私人工单')")
 assert staff.call('/support/tickets')['counts']['all']==1
 staff.call('/tickets/'+str(tid),status=400);staff.call('/tickets/'+str(tid),'POST',{'body':'wrong endpoint'},400)
 for uid in [admin_id,staff_id]:
  private_tid=int(sql(f'SELECT id FROM tickets WHERE user_id={uid} LIMIT 1'));staff.call('/support/tickets/'+str(private_tid),status=400);staff.call('/support/tickets/'+str(private_tid),'POST',{'body':'no'},400)
 csrf=staff.csrf;staff.csrf='';staff.call('/support/tickets/'+str(tid),'POST',{'body':'no csrf'},403);staff.csrf=csrf
 staff.call('/support/tickets/'+str(tid),'POST',{'body':'<script>客服回复</script>'})
 assert customer.call('/tickets/'+str(tid))['ticket']['status']=='answered';assert customer.call('/tickets/'+str(tid))['messages'][-1]['role']=='support'
 mid=sql(f'SELECT max(id) FROM ticket_messages WHERE ticket_id={tid}');assert sql(f"SELECT count(*) FROM mail_jobs WHERE dedupe='ticket-reply-{mid}'")=='1'
 customer.call('/tickets/'+str(tid),'POST',{'body':'还有问题'});assert staff.call('/support/tickets/'+str(tid))['ticket']['status']=='open'
 staff.call('/support/tickets/'+str(tid),'POST',{'body':'','close':True});staff.call('/support/tickets/'+str(tid),'POST',{'body':'closed'},400)
 assert staff.call('/support/tickets?status=closed')['counts']['closed']==1
 assert sql("SELECT count(*) FROM audit_events WHERE action IN ('support.ticket.reply','support.ticket.close')")=='2'
 withdrawal_tid=customer.call('/tickets/0','POST',{'subject':'提现管理员处理','body':'资金请求'})['id']
 sql(f"INSERT INTO withdrawals(user_id,ticket_id,amount_cents,method,destination,chain,idempotency) VALUES({target_id},{withdrawal_tid},100,'alipay','private-payment-destination','',gen_random_uuid())")
 assert all(t['id']!=withdrawal_tid for t in staff.call('/support/tickets')['items'])
 staff.call('/support/tickets/'+str(withdrawal_tid),status=400);staff.call('/support/tickets/'+str(withdrawal_tid),'POST',{'body':'no'},400)
 assert 'private-payment-destination' not in json.dumps(staff.call('/support/tickets'))
 passed('support replies/close, user reply reopening, CSRF, notification enqueue, escaped content source and operation audit')
 # Automatic closure uses answered state for support exactly as for admins.
 auto_tid=customer.call('/tickets/0','POST',{'subject':'自动关闭','body':'等待回复'})['id'];staff.call('/support/tickets/'+str(auto_tid),'POST',{'body':'答复'})
 sql(f"UPDATE tickets SET updated_at=now()-interval '4 days' WHERE id={auto_tid}")
 for _ in range(160):
  if sql(f'SELECT status FROM tickets WHERE id={auto_tid}')=='closed':break
  time.sleep(.25)
 else:raise AssertionError('Answered ticket did not auto-close')
 # Protected resource gates including anonymous/user/support/admin.
 dist=pathlib.Path(__file__).resolve().parents[1]/'web/dist'
 support_asset='/'+next((dist/'support-assets').glob('*.js')).relative_to(dist).as_posix();admin_asset='/'+next((dist/'admin-assets').glob('*.js')).relative_to(dist).as_posix()
 for client,expected in [(anon,401),(customer,403),(staff,200),(admin,200)]:
  try:r=client.op.open(origin+support_asset,timeout=20)
  except urllib.error.HTTPError as e:r=e
  assert r.status==expected,(r.status,expected);assert r.headers.get('Cache-Control')=='no-store';r.read()
 try:staff.op.open(origin+admin_asset);raise AssertionError('Admin asset exposed')
 except urllib.error.HTTPError as e:assert e.code==403
 passed('support auto-close and protected resource boundaries')
 savecfg(smtp_host='');sql('DELETE FROM rate_limits')
 if os.environ.get('ASTRIVA_SUPPORT_BROWSER')=='1':
  fixture={'origin':origin,'password':pw,'admin':email,'support':'support@example.test','user':'customer@example.test','support_id':staff_id,'user_id':target_id,'root':str(root)}
  fp=root/'browser.private.json';fp.write_text(json.dumps(fixture));fp.chmod(0o600)
  subprocess.run(['node',str(pathlib.Path(__file__).with_name('support-invites-browser.mjs')),str(fp)],env=env,check=True)
  subprocess.run(['node',str(pathlib.Path(__file__).with_name('ticket-images-browser.mjs')),str(fp)],env=env,check=True)
  fp.unlink();passed('desktop/mobile support workspace, role/invite controls and private chunk loading')
 admin.call('/admin/users/'+str(staff_id),'PUT',edit(staff_id,role='user'));staff.call('/support/overview',status=401);staff.login('support@example.test');staff.call('/support/overview',status=403)
 admin.call('/admin/users/'+str(admin_id),'PUT',edit(admin_id,role='support'),400)
 passed('role revocation invalidates live sessions and last-administrator protection remains enforced')
 print('ALL',len(checks),'SUPPORT/INVITE GROUPS PASSED; artifacts:',root,flush=True)
finally:
 if process:process.terminate();process.wait(timeout=20)
