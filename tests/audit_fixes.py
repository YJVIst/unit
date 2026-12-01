#!/usr/bin/env python3
"""Focused audit regression: isolated *_test DB, no real mail/payment/SSH."""
from enrollment import renew
import pathlib,sys,os,json,time,uuid,hashlib,urllib.parse,urllib.request,urllib.error,concurrent.futures
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
env['ASTRIVA_TRUST_PROXY']='true'
def restart():
 global process
 process.terminate();process.wait(timeout=10);start()
def wait(fn):
 for _ in range(100):
  if fn():return
  time.sleep(.1)
 raise AssertionError('Worker timeout')
def raw_code(path,mail,ip):
 req=urllib.request.Request(origin+'/api'+path,data=json.dumps({'email':mail}).encode(),headers={'Origin':origin,'Content-Type':'application/json','X-Requested-With':'Astriva','X-Real-IP':'198.51.100.'+str(ip)})
 try:r=urllib.request.urlopen(req,timeout=10)
 except urllib.error.HTTPError as e:r=e
 return r.status,json.loads(r.read())
def create_user(name):
 c=Client();mail=name+'@example.test';pw='Audit-fixture-password-2026'
 uid=c.call('/register','POST',{'email':mail,'name':name,'password':pw},201)[0]['user']['id'];c.login(mail,pw)
 return c,uid,mail
def plan(name):return a.call('/admin/plans','POST',{'name':name,'description':'','price_cents':1000,'duration_days':30,'traffic_bytes':1000000,'enabled':True,'prices':{'monthly':1000}})[0]['id']
def order(c,p):return c.call('/orders','POST',{'plan_id':p,'cycle':'monthly','idempotency':str(uuid.uuid4())})[0]
def checkout(c,o):return c.call('/orders/'+str(o['id'])+'/checkout','POST',{'method_id':mid,'use_balance':False,'expected_external_cents':o['amount_cents']})[0]
def notify(ch):
 f=dict(urllib.parse.parse_qsl(urllib.parse.urlsplit(ch['url']).query));f={k:f[k] for k in ['pid','type','out_trade_no','name','money']}
 f.update(trade_status='TRADE_SUCCESS',trade_no='test-'+f['out_trade_no'],sign_type='MD5')
 f['sign']=hashlib.md5(('&'.join(k+'='+f[k] for k in sorted(f) if k not in ['sign','sign_type'] and f[k]!='')+'fixture-merchant-key').encode()).hexdigest()
 with urllib.request.urlopen(origin+'/payment/notify?'+urllib.parse.urlencode(f)) as r:assert r.status==200 and r.read()==b'success'
def delete_user(uid,mail):
 a.call('/admin/users/'+str(uid),'DELETE',{'version':int(sql(f'SELECT edit_version FROM users WHERE id={uid}')),'email':mail,'grant_id':None})
def raw(c,path,method,body=None):
 req=urllib.request.Request(origin+'/api'+path,method=method,data=None if body is None else json.dumps(body).encode(),headers={'Origin':origin,'Content-Type':'application/json','X-Requested-With':'Astriva','X-CSRF-Token':c.csrf})
 try:r=c.op.open(req,timeout=20)
 except urllib.error.HTTPError as e:r=e
 return r.status,json.loads(r.read())
try:
 sql("INSERT INTO mail_jobs(dedupe,recipient,subject,body,status,attempts,next_at) VALUES('crash','nobody@example.test','fixture','fixture','sending',5,now()-interval '5 minutes'),('retryable','nobody@example.test','fixture','fixture','sending',3,now()-interval '5 minutes')")
 start();a=Client();a.login(email,secret);u,uid,mail=create_user('audit')
 wait(lambda:sql("SELECT status FROM mail_jobs WHERE dedupe='crash'")=='failed')
 assert sql("SELECT attempts FROM mail_jobs WHERE dedupe='retryable'")=='4'
 jid=int(sql("SELECT id FROM mail_jobs WHERE dedupe='crash'"))
 assert '未确认' in sql(f'SELECT last_error FROM mail_jobs WHERE id={jid}')
 u.call(f'/admin/mail-jobs/{jid}/retry','POST',{},403)
 a.call(f'/admin/mail-jobs/{jid}/retry','POST',{})
 a.call(f'/admin/mail-jobs/{jid}/retry','POST',{},400)
 assert sql(f'SELECT attempts FROM mail_jobs WHERE id={jid}')=='0'
 passed('expired final mail claim becomes failed, earlier claims resume, admin-only retry cannot be repeated')
 sql("UPDATE security_settings SET config=config||'{\"smtp_host\":\"127.0.0.1\",\"smtp_port\":9,\"smtp_from\":\"audit@example.test\",\"turnstile_enabled\":true,\"turnstile_login\":true}'::jsonb")
 for path,scope in [('/login/email/request','email-login-send-global'),('/password-reset/request','recovery-send-global')]:
  # Check route names explicitly; each invalid CAPTCHA must leave actual send budget intact.
  for i in range(201):
   status,body=raw_code(path,mail,1+i//15);assert status==400,(path,status,body)
  assert sql(f"SELECT count(*) FROM rate_limits WHERE key LIKE '{scope}:%'")=='0'
 sql("UPDATE security_settings SET config=config||'{\"turnstile_enabled\":false}'::jsonb; DELETE FROM rate_limits")
 for path,scope,table in [('/login/email/request','email-login-send-global','email_logins'),('/password-reset/request','recovery-send-global','password_recoveries')]:
  assert raw_code(path,'missing@example.test',50)[0]==200
  assert sql(f"SELECT count(*) FROM rate_limits WHERE key LIKE '{scope}:%'")=='0'
  assert raw_code(path,mail,51)[0]==200
  assert sql(f"SELECT hits FROM rate_limits WHERE key LIKE '{scope}:%'")=='1'
  assert sql(f'SELECT count(*) FROM {table} WHERE user_id={uid}')=='1'
  sql(f"UPDATE rate_limits SET hits=200 WHERE key LIKE '{scope}:%'; DELETE FROM rate_limits WHERE key NOT LIKE '%global:%'")
  assert raw_code(path,mail,52)[0]==429
  assert raw_code(path,'unknown@example.test',53)[0]==429
 sql('DELETE FROM rate_limits; DELETE FROM email_logins; DELETE FROM password_recoveries')
 passed('invalid CAPTCHA and missing accounts never spend mail quota; eligible delivery reserves it, exhausted response does not reveal accounts')
 # Contenders cannot reserve more than the last available delivery slot.
 sql("INSERT INTO users(name,email,password_hash) SELECT 'Quota fixture','quota-'||n||'@example.test',password_hash FROM users CROSS JOIN generate_series(1,8) n WHERE id=1")
 assert raw_code('/login/email/request',mail,70)[0]==200
 sql("UPDATE rate_limits SET hits=199 WHERE key LIKE 'email-login-send-global:%'; DELETE FROM email_logins")
 with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
  statuses=list(pool.map(lambda i:raw_code('/login/email/request',f'quota-{i}@example.test',70+i)[0],range(1,9)))
 assert statuses.count(200)==1 and statuses.count(429)==7,statuses
 assert sql("SELECT hits FROM rate_limits WHERE key LIKE 'email-login-send-global:%'")=='200'
 assert sql('SELECT count(*) FROM email_logins')=='1'
 sql("DELETE FROM email_logins; DELETE FROM users WHERE email LIKE 'quota-%@example.test'; DELETE FROM rate_limits")
 passed('concurrent code requests atomically reserve the last global send slot without overshooting')
 # A failure during the second recipient must roll back the entire batch.
 sql("DELETE FROM mail_jobs; CREATE FUNCTION fail_notice() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.dedupe LIKE 'notice-%' AND (SELECT count(*) FROM mail_jobs WHERE dedupe LIKE 'notice-%')>=1 THEN RAISE EXCEPTION 'isolated test fault'; END IF; RETURN NEW; END $$; CREATE TRIGGER fail_notice BEFORE INSERT ON mail_jobs FOR EACH ROW EXECUTE FUNCTION fail_notice()")
 batch={'message':'Audit notification','idempotency':str(uuid.uuid4())}
 a.call('/admin/mail-notice','POST',batch,500)
 assert sql('SELECT count(*) FROM mail_jobs')=='0' and sql('SELECT count(*) FROM mail_notice_batches')=='0'
 sql('DROP TRIGGER fail_notice ON mail_jobs; DROP FUNCTION fail_notice()')
 assert a.call('/admin/mail-notice','POST',batch)[0]['queued']==2
 with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
  assert all(v[0]['queued']==2 for v in pool.map(lambda _:a.call('/admin/mail-notice','POST',batch),range(2)))
 assert sql("SELECT count(*) FROM mail_jobs WHERE dedupe LIKE 'notice-%'")=='2'
 a.call('/admin/mail-notice','POST',batch|{'message':'Different'},400)
 u.call('/admin/mail-notice','POST',batch,403)
 passed('notice batch failure rolls back all recipients; response retry and concurrent requests deduplicate; altered payload and ordinary users rejected')
 sql('DELETE FROM rate_limits')
 a.call('/admin/payment-methods/0','PUT',{'name':'Fixture','type':'wxpay','gateway':'https://merchant.example.test/submit.php','pid':'123','secret':'fixture-merchant-key','enabled':True,'fee_bps':0})
 mid=a.call('/payment-methods')[0]['items'][0]['id'];pid=plan('History plan')
 for kind in ['plan','topup']:
  victim,vid,vmail=create_user('deleted-'+kind)
  o=order(victim,pid) if kind=='plan' else victim.call('/wallet/topup','POST',{'amount_cents':300,'idempotency':str(uuid.uuid4())})[0]
  ch=checkout(victim,o);victim.call('/orders/'+str(o['id'])+'/cancel','POST',{});delete_user(vid,vmail)
  notify(ch);notify(ch)
  assert sql(f'SELECT balance_cents FROM users WHERE id={vid}')=='0'
  assert sql(f"SELECT status FROM payment_attempts WHERE order_id={o['id']}")=='review'
  assert sql(f"SELECT count(*) FROM balance_ledger WHERE user_id={vid}")=='0'
  listed=a.call('/admin/orders?status=review')[0];assert any(x['id']==o['id'] and x['payment_review']['amount_cents']==o['amount_cents'] for x in listed['items'])
  u.call(f"/admin/orders/{o['id']}/refund-confirm",'POST',{'reference':'refund-test'},403)
  a.call(f"/admin/orders/{o['id']}/refund-confirm",'POST',{'reference':''},400)
  a.call(f"/admin/orders/{o['id']}/refund-confirm",'POST',{'reference':'refund-test'})
  a.call(f"/admin/orders/{o['id']}/refund-confirm",'POST',{'reference':'refund-test'})
  a.call(f"/admin/orders/{o['id']}/refund-confirm",'POST',{'reference':'different-refund'},400)
  notify(ch);assert sql(f"SELECT status FROM payment_attempts WHERE order_id={o['id']}")=='refunded'
  assert sql(f"SELECT count(*) FROM audit_events WHERE action='payment.refund_confirm' AND target_id={o['id']}")=='1'
 passed('deleted-user plan and topup callbacks create one review without trapped balance; external refund confirmation is authorized, audited and idempotent')
 sql('DELETE FROM rate_limits')
 # Active grant and pending order prevent physical deletion; historical records survive.
 o=order(u,pid);ch=checkout(u,o)
 a.call(f'/admin/plans/{pid}','DELETE',status=400)
 notify(ch);gid=int(sql(f'SELECT id FROM grants WHERE user_id={uid} AND enabled'))
 a.call(f'/admin/plans/{pid}','DELETE',status=400)
 a.call(f'/admin/grants/{gid}','DELETE')
 pending=order(u,pid);late=checkout(u,pending);u.call(f"/orders/{pending['id']}/cancel",'POST',{})
 a.call(f'/admin/plans/{pid}','DELETE')
 assert sql(f'SELECT count(*) FROM plans WHERE id={pid}')=='0'
 assert sql(f'SELECT plan_id IS NULL FROM grants WHERE id={gid}')=='t'
 assert sql(f'SELECT plan_name FROM grants WHERE id={gid}')=='History plan'
 assert sql(f"SELECT plan_id IS NULL AND plan_name='History plan' FROM orders WHERE id={o['id']}")=='t'
 assert any(g['id']==gid for g in a.call('/admin/grants')[0]['items'])
 notify(late);notify(late)
 assert sql(f'SELECT balance_cents FROM users WHERE id={uid}')=='1000'
 passed('plans are physically removed only without live references; order/grant history survives and late payment for a removed plan credits exactly once')
 # Node/update counts use real current records, never placeholders or removed nodes.
 sid=a.call('/admin/servers','POST',{'name':'Fixture'})[0]['id']
 p=plan('Node-bound');node={'name':'Fixture node','server_id':sid,'address':'node.example.test','port':20443,'sni':'node.example.test','insecure':False,'padding':[],'cert_mode':'self_signed','cert_domain':'node.example.test','acme_email':'','certificate':'','private_key':'','enabled':False,'plan_ids':[p]}
 nid=a.call('/admin/nodes','POST',node)[0]['id'];a.call(f'/admin/plans/{p}','DELETE',status=400)
 sql(f"UPDATE servers SET deploy_state='installing' WHERE id={sid}; INSERT INTO server_updates(id,server_id,version,state,actor_id) VALUES('{uuid.uuid4()}',{sid},'0.0.0','pending',1)")
 stats=a.call('/admin/stats')[0]
 assert stats['total_nodes']==1 and stats['service_queue']==2
 expected=int(sql("SELECT count(*) FROM mail_jobs WHERE status IN('pending','sending','migration_wait')"))
 assert stats['mail_queue']==expected
 u.call('/admin/stats',status=403)
 a.call(f'/admin/nodes/{nid}','DELETE');a.call(f'/admin/plans/{p}','DELETE')
 assert a.call('/admin/stats')[0]['total_nodes']==0
 passed('dashboard reports actual mail/node/server-task counts, includes disabled nodes, excludes deleted nodes, and remains admin-only')
 for mode in ['node','grant','order']:
  for i in range(2):
   sql('DELETE FROM rate_limits')
   rp=plan('Race '+mode+str(i))
   path,body,c=(('/admin/nodes',node|{'plan_ids':[rp],'port':20500+i},a) if mode=='node' else (('/admin/grants',{'user_id':uid,'plan_id':rp},a) if mode=='grant' else ('/orders',{'plan_id':rp,'cycle':'monthly','idempotency':str(uuid.uuid4())},u)))
   with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
    delete=pool.submit(raw,a,f'/admin/plans/{rp}','DELETE');create=pool.submit(raw,c,path,'POST',body)
    ds,dr=delete.result();cs,cr=create.result()
   assert (ds,cs) in [(200,400),(400,200)],(mode,ds,dr,cs,cr)
   if cs==200:
    if mode=='node':a.call(f"/admin/nodes/{cr['id']}",'DELETE')
    elif mode=='grant':a.call(f"/admin/grants/{cr['id']}",'DELETE')
    else:u.call(f"/orders/{cr['id']}/cancel",'POST',{})
    a.call(f'/admin/plans/{rp}','DELETE')
   assert sql(f'SELECT count(*) FROM plans WHERE id={rp}')=='0'
 passed('physical deletion races against node binding, grant assignment and order creation preserve live-reference constraints')
 if os.environ.get('ASTRIVA_AUDIT_BROWSER'):
  # Leave a review visible to validate the new interaction without real transactions.
  sql("UPDATE payment_attempts SET status='review',resolved_at=NULL,refund_reference='' WHERE order_id=(SELECT min(order_id) FROM payment_attempts WHERE status='refunded')")
  browser=root/'audit-browser.json';browser.write_text(json.dumps({'origin':origin,'email':email,'password':secret,'output':str(root)}));browser.chmod(0o600)
  __import__('subprocess').run(['node',str(pathlib.Path(__file__).with_name('audit-fixes-browser.mjs')),str(browser)],check=True)
 print('Focused audit checks:',len(checks),'Artifacts:',root,flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
