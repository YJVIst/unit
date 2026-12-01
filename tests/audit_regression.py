"""Security regressions on an existing isolated suite fixture. Usage: script BINARY FIXTURE_JSON. Never use a production database."""
from pathlib import Path
from enrollment import configuration
import sys,tempfile
import os,json,subprocess,urllib.parse,urllib.request,urllib.error,http.cookiejar,time,uuid,concurrent.futures
os.umask(0o077);root=Path(tempfile.mkdtemp(prefix='astriva-security-regression-'));f=json.loads(Path(sys.argv[2]).read_text());e={**os.environ}
for l in Path(f['test_env']).read_text().splitlines():
 if l and not l.startswith('#'):k,v=l.split('=',1);e[k]=v
u=urllib.parse.urlsplit(e['DATABASE_URL']);assert u.path.endswith('_test');args=['psql','-h',u.hostname,'-p',str(u.port or 5432),'-U',urllib.parse.unquote(u.username),'-d',u.path[1:],'-At','-v','ON_ERROR_STOP=1'];pg={**os.environ,'PGPASSWORD':urllib.parse.unquote(u.password)}
def sql(q):return subprocess.check_output(args,input=q,text=True,env=pg,stderr=subprocess.PIPE).strip()
sql("DELETE FROM rate_limits; UPDATE telegram_settings SET enabled=false; UPDATE security_settings SET config=config||'{\"smtp_host\":\"\",\"image_captcha_enabled\":false,\"turnstile_enabled\":false}'::jsonb")
e.update(ASTRIVA_TRUST_PROXY='true',ASTRIVA_TELEGRAM_TEST_API='http://127.0.0.1:9');origin=e['ASTRIVA_ORIGIN'];jar=http.cookiejar.CookieJar();client=urllib.request.build_opener(urllib.request.HTTPCookieProcessor(jar));csrf=''
def call(path,method='GET',body=None,headers=None,anon=False):
 h={'Origin':origin,'X-Requested-With':'Astriva','X-CSRF-Token':csrf,**(headers or {})};req=urllib.request.Request(origin+path,data=None if body is None else json.dumps(body).encode(),method=method,headers={**h,'Content-Type':'application/json'})
 try:r=(urllib.request.urlopen(req,timeout=15) if anon else client.open(req,timeout=15))
 except urllib.error.HTTPError as ex:r=ex
 raw=r.read()
 try:data=json.loads(raw)
 except Exception:data=raw.decode()
 return r.status,data
log=(root/'panel-repro-server.log').open('w');p=subprocess.Popen([str(Path(sys.argv[1]).resolve()),'serve'],env=e,stdout=log,stderr=log);report={};holder=None
try:
 for _ in range(80):
  try:
   if call('/api/health')[0]==200:break
  except Exception:pass
  time.sleep(.1)
 status,b=call('/api/login','POST',{'email':f['admin_email'],'password':f['admin_password']});assert status==200;csrf=b['csrf']
 s,b=call('/api/admin/servers','POST',dict(name='审计隔离节点'));assert s==200;sid=b['id']
 headers={'Authorization':'Bearer '+configuration(b)['token']}
 s,b=call('/api/admin/plans','POST',dict(name='审计套餐',description='',price_cents=1000,duration_days=30,traffic_bytes=1048576,enabled=True));assert s==200;pid=b['id']
 s,b=call('/api/admin/users','POST',dict(name='审计用户',email='audit-'+uuid.uuid4().hex[:8]+'@example.test',password='Audit-test-password-2026'));assert s==200;uid=b['id']
 s,b=call('/api/admin/nodes','POST',dict(name='审计节点',server_id=sid,address='192.0.2.234',port=24443,sni='audit.example.test',insecure=False,padding=[],cert_mode='self_signed',cert_domain='audit.example.test',acme_email='',certificate='',private_key='',enabled=True,plan_ids=[pid]));assert s==200;nid=b['id']
 s,b=call('/api/admin/grants','POST',dict(user_id=uid,plan_id=pid));assert s==200;gid=b['id']
 s,d=call('/api/agent/config',headers=headers);assert s==200 and d['nodes'][0]['users'];rev=d['revision']
 hb=dict(version='0.7.0',core_version='1.14.4-yjunit.2',revision=rev,running=True,error='',usage=[dict(run_id=str(uuid.uuid4()),grant_id=gid,node_id=nid,multiplier_bps=10000,upload=2097152,download=0)],timestamp=int(time.time())-301)
 status,body=call('/api/agent/heartbeat','POST',hb,headers);assert status==400
 assert sql(f'SELECT upload+download FROM grants WHERE id={gid}')=='0'
 s,config=call('/api/agent/config',headers=headers);assert s==200 and any(x['grant_id']==gid for x in config['nodes'][0]['users'])
 s,_=call('/api/agent/config',headers={**headers,'If-None-Match':rev});assert s==304
 report['clock_skew']={'heartbeat_status':status,'billed_bytes':0,'quota_bytes':1048576,'reported_bytes':2097152,'config_still_authorizes_user':True,'config_conditional_status':s}
 hb['timestamp']=0;s,_=call('/api/agent/heartbeat','POST',hb,headers);assert s==200
 report['clock_skew']['legacy_zero_accepted']=True
 print('PASS skew rejection retains counters; legacy retry charges exactly once',flush=True)
 hb['timestamp']=int(time.time());s,_=call('/api/agent/heartbeat','POST',hb,headers);assert s==200
 assert sql(f'SELECT upload+download FROM grants WHERE id={gid}')=='2097152'
 s,config=call('/api/agent/config',headers=headers);assert s==200 and not config['nodes'][0]['users']
 s,n=call('/api/admin/nodes');assert s==200
 s,_=call('/api/admin/nodes/order','POST',{'ids':[x['id'] for x in n['items']]},{'X-Real-IP':'198.51.100.77'});assert s==200
 ip=sql("SELECT ip FROM audit_events WHERE action='node.reorder' ORDER BY id DESC LIMIT 1");assert ip=='198.51.100.77'
 report['audit_ip']={'trusted_proxy':True,'supplied_client_ip':'198.51.100.77','recorded_ip':ip}
 print('PASS node reorder audit uses trusted proxy client IP',flush=True)
 s,detail=call(f'/api/admin/users/{uid}');assert s==200
 s,_=call(f'/api/admin/users/{uid}/rotate','POST',{'version':detail['edit_version'],'grant_id':gid},{'X-Real-IP':'198.51.100.78'});assert s==200
 assert sql("SELECT ip FROM audit_events WHERE action='admin.subscription_rotate' ORDER BY id DESC LIMIT 1")=='198.51.100.78'
 print('PASS subscription rotation audit uses trusted proxy client IP',flush=True)
 # Bounded fault injection: eight anonymous callbacks while an existing transaction owns the billing lock.
 holder=subprocess.Popen(args,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,env=pg)
 holder.stdin.write("BEGIN; SELECT pg_advisory_xact_lock(738121); SELECT 'LOCKED';\n");holder.stdin.flush()
 while holder.stdout.readline().strip()!='LOCKED':pass
 existing=sql("SELECT id FROM payment_attempts LIMIT 1")
 def notify(i):
  fields={'out_trade_no':existing if i%2 and existing else uuid.uuid4().hex}
  if i%2:fields.update(sign='0'*32,pid='1',type='alipay',trade_status='TRADE_SUCCESS',money='1.00',trade_no='invalid-test')
  return call('/payment/notify?'+urllib.parse.urlencode(fields),anon=True)[0]
 with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
  futures=[pool.submit(notify,i) for i in range(8)]
  codes=[f.result(timeout=10) for f in futures]
  waiters=int(sql("SELECT count(*) FROM pg_stat_activity WHERE datname=current_database() AND wait_event='advisory'"))
  begin=time.monotonic();health,_=call('/api/health',anon=True);elapsed=time.monotonic()-begin
 assert waiters==0 and health==200 and all(c==400 for c in codes)
 holder.stdin.write('ROLLBACK;\n\\q\n');holder.stdin.flush();holder.wait(timeout=10);holder=None
 report['callback_lock_boundary']={'invalid_callbacks':codes,'billing_lock_waiters':waiters,'health':health,'elapsed_seconds':round(elapsed,2)}
 print('PASS missing/invalid signatures reject before the global billing lock; health remains available',flush=True)
 (root/'security-regression.json').write_text(json.dumps(report,ensure_ascii=False,indent=2))
finally:
 if holder:holder.terminate();holder.wait(timeout=5)
 p.terminate();p.wait(timeout=15);log.close()
