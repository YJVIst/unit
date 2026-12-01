#!/usr/bin/env python3
"""Repeatable 1,000-server/node load test. Destructive fixtures only in guarded *_test DB."""
import runpy,pathlib,json,uuid,hashlib,time,concurrent.futures,urllib.request,urllib.error,os,statistics,subprocess
n=runpy.run_path(str(pathlib.Path(__file__).with_name('wallet.py')))
for key in ['sql','Client','state','start','passed','root','scope','savecfg','edit']:globals()[key]=n[key]
report={'fleet':1000,'users':1001,'concurrency':32,'measurements':{},'assertions':[]}
def batch(name,jobs,workers=32):
 start_time=time.perf_counter()
 with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as pool:results=list(pool.map(lambda job:timed(job),jobs))
 duration=time.perf_counter()-start_time;times=sorted(v[0] for v in results)
 report['measurements'][name]={'requests':len(results),'seconds':round(duration,3),'requests_per_second':round(len(results)/duration,1),'p50_ms':round(statistics.median(times)*1000,2),'p95_ms':round(times[int((len(times)-1)*.95)]*1000,2),'p99_ms':round(times[int((len(times)-1)*.99)]*1000,2),'max_ms':round(max(times)*1000,2)}
 print(name,report['measurements'][name],flush=True);return [v[1] for v in results]
def timed(job):
 t=time.perf_counter();v=job();return time.perf_counter()-t,v
try:
 state['log']=(root/'scale-server.log').open('w');start();sql('DELETE FROM rate_limits;');a=Client();a.login(scope['email'],scope['secret']);origin=scope['origin']
 tokens=[uuid.uuid4().hex+uuid.uuid4().hex for _ in range(1000)];runs=[str(uuid.uuid4()) for _ in tokens]
 inserts=[]
 for i,t in enumerate(tokens):inserts.append(f"({10000+i},'压力测试服务器{i}','198.18.{i//250}.{i%250+1}',22,'SHA256:fixture',decode('{hashlib.sha256(t.encode()).hexdigest()}','hex'))")
 sql("INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES"+','.join(inserts)+";")
 sql("INSERT INTO plans(id,name,duration_days,traffic_bytes,prices) SELECT 20000+i,'压力套餐'||i,30,1099511627776,'{\"monthly\":1000,\"reset\":100}'::jsonb FROM generate_series(0,24)i; INSERT INTO users(id,email,name,password_hash) SELECT 10000+i,'load'||i||'@example.test','并发用户'||i,(SELECT password_hash FROM users WHERE email='wallet@example.test') FROM generate_series(0,1000)i; INSERT INTO grants(id,user_id,plan_id,quota_bytes,expires_at) SELECT id,id,20000+(id-10000)%25,1099511627776,now()+interval '60 days' FROM users WHERE id BETWEEN 10000 AND 11000; INSERT INTO proxy_credentials SELECT u.id,c.password,c.token,decode(md5(u.email)||md5(u.email),'hex') FROM users u CROSS JOIN (SELECT password,token FROM proxy_credentials LIMIT 1)c WHERE u.id BETWEEN 10000 AND 11000;")
 sql("INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain,certificate,private_key,cert_sha256,sort_order,multiplier_bps) SELECT s.id,s.id,'压力测试节点'||s.id,s.host,20443,'load.example.test','self_signed','load.example.test',n.certificate,n.private_key,n.cert_sha256,s.id,10000+((s.id-10000)%3)*5000 FROM servers s CROSS JOIN (SELECT certificate,private_key,cert_sha256 FROM nodes WHERE certificate<>'' LIMIT 1)n WHERE s.id BETWEEN 10000 AND 10999; INSERT INTO node_plans SELECT id,20000+(id-10000)%25 FROM nodes WHERE id BETWEEN 10000 AND 10999; INSERT INTO node_plans SELECT id,20000 FROM nodes WHERE id BETWEEN 10000 AND 10999 ON CONFLICT DO NOTHING; ANALYZE;")
 def agent(i,path,body=None):
  req=urllib.request.Request(origin+'/api/agent/'+path,headers={'Authorization':'Bearer '+tokens[i],'Content-Type':'application/json'},data=None if body is None else json.dumps(body).encode())
  try:r=urllib.request.urlopen(req,timeout=60)
  except urllib.error.HTTPError as e:raise AssertionError((path,e.code,e.read()[:200]))
  return json.loads(r.read())
 configs=batch('fleet_config_initial',[lambda i=i:agent(i,'config') for i in range(1000)])
 def hb(i,amount):
  usage=[{'run_id':runs[i],'grant_id':g,'node_id':10000+i,'multiplier_bps':10000+(i%3)*5000,'upload':amount*101,'download':amount*203} for g in [10000+i,11000]]
  if i%2:usage.reverse()
  return agent(i,'heartbeat',{'version':'0.5.0','core_version':'fixture','revision':configs[i]['revision'],'running':True,'error':'','usage':usage})
 jobs=[lambda i=i,r=r:hb(i,r) for r in [1,3,3,2] for i in range(1000)]
 batch('heartbeat_duplicate_reordered_shared_user',jobs)
 expected_up=sum((303*(10000+i%3*5000))//10000 for i in range(1000));expected_down=sum((609*(10000+i%3*5000))//10000 for i in range(1000))
 assert sql("SELECT upload||','||download FROM grants WHERE id=11000")==f'{expected_up},{expected_down}'
 assert sql("SELECT count(*) FROM grants WHERE id BETWEEN 10000 AND 10999 AND (upload<>303*(10000+((id-10000)%3)*5000)/10000 OR download<>609*(10000+((id-10000)%3)*5000)/10000)")=='0'
 assert sql("SELECT sum(billed_upload)||','||sum(billed_download) FROM daily_usage WHERE user_id BETWEEN 10000 AND 11000")==f'{expected_up*2},{expected_down*2}'
 assert sql("SELECT count(*) FROM usage_cursors WHERE server_id BETWEEN 10000 AND 10999")=='2000'
 report['assertions'].append('Exact grants and daily totals for 4,000 duplicated/out-of-order concurrent heartbeats; 1,000 servers sharing one user; multiplier integer rounding; no extra cursors')
 batch('device_admission_1000_users',[lambda i=i:agent(i,'device-admit',{'grant_id':10000+i,'node_id':10000+i,'ip':f'203.0.{i//250}.{i%250+1}'}) for i in range(1000)])
 sql('UPDATE users SET device_limit=3 WHERE id=11000;')
 admissions=batch('shared_user_device_race',[lambda i=i:agent(i,'device-admit',{'grant_id':11000,'node_id':10000+i,'ip':f'192.0.2.{i+1}'}) for i in range(128)])
 assert sum(x['allowed'] for x in admissions)==3
 report['assertions'].append('Across 128 concurrent source IPs only 3 are admitted for the same limited user')
 def snapshot(i):return agent(i,'devices',{'devices':[{'grant_id':10000+i,'node_id':10000+i,'ip':f'203.0.{i//250}.{i%250+1}'}]})
 batch('device_snapshots_1000_servers',[lambda i=i:snapshot(i) for i in range(1000)])
 batch('fleet_config_steady',[lambda i=i:agent(i,'config') for i in range(1000)])
 batch('admin_server_lists',[lambda:a.call('/admin/servers') for _ in range(40)],8)
 batch('admin_node_lists',[lambda:a.call('/admin/nodes') for _ in range(40)],8)
 batch('admin_users_search_pages',[lambda i=i:a.call('/admin/users?page='+str(i%20+1)+'&q=load') for i in range(100)],16)
 # Different administrators editing different users, plus stale edits on one user.
 edits=[(10000+i,edit(a,10000+i,balance_cents=100+i)) for i in range(100)]
 batch('multi_user_admin_updates',[lambda uid=uid,b=b:a.call('/admin/users/'+str(uid),'PUT',b) for uid,b in edits],16)
 assert sql('SELECT count(*) FROM users WHERE id BETWEEN 10000 AND 10099 AND balance_cents<>id-10000+100')=='0'
 uid,b=edits[0];b=edit(a,uid,balance_cents=999);a.call('/admin/users/'+str(uid),'PUT',b);a.call('/admin/users/'+str(uid),'PUT',b,400)
 report['assertions'].append('100 concurrent user settings/balance updates preserved; stale same-user edit rejected')
 # Preserve this isolated fixture for the layout/pagination browser checks; never contains production secrets.
 meta={'origin':origin,'email':scope['email'],'password':scope['secret'],'root':str(root),'env':state['env'],'report':report}
 output=pathlib.Path(os.environ.get('ASTRIVA_SCALE_OUTPUT',str(root/'scale-fixture.json')));output.touch(mode=0o600);output.write_text(json.dumps(meta));output.chmod(0o600)
 p=pathlib.Path(str(output).replace('.json','-report.json'));p.write_text(json.dumps(report,indent=2));p.chmod(0o600)
 passed('1,000 servers + 1,000 nodes + 1,001 users: load, authorization, exact accounting and concurrency checks')
 print('Scale report:',p,flush=True)
finally:
 if state.get('process') and state['process'].poll() is None:state['process'].terminate();state['process'].wait(timeout=10)
