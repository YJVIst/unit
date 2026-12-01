#!/usr/bin/env python3
"""Isolated real-PG regression: heartbeat server row lock vs device admission.
Also checks duplicate/multiplier charging and authorization boundaries.
"""
import hashlib, concurrent.futures, uuid
from pathlib import Path
fixture=Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(Path(__file__).with_name('api.py')),'exec'))
token='c'*64;headers={'Authorization':'Bearer '+token};report={}
def call(path,body):
 req=urllib.request.Request(origin+'/api/agent/'+path,data=json.dumps(body).encode(),headers={**headers,'Content-Type':'application/json'})
 try:response=urllib.request.urlopen(req,timeout=12)
 except urllib.error.HTTPError as e:response=e
 return json.loads(response.read()),response.status
try:
 sql("INSERT INTO users(id,email,name,password_hash) SELECT i,'lock'||i||'@example.test','fixture',(SELECT password_hash FROM users WHERE id=1) FROM generate_series(2,3)i; INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit) VALUES(100,'fixture',30,1000000,1); INSERT INTO grants(id,user_id,plan_id,quota_bytes,expires_at) SELECT i,i,100,1000000,now()+interval '1 day' FROM generate_series(2,3)i;")
 sql(f"INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES(100,'fixture','192.0.2.1',22,'fixture',decode('{hashlib.sha256(token.encode()).hexdigest()}','hex')); INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain,multiplier_bps) VALUES(1000,100,'node','node.example.test',20443,'node.example.test','acme','node.example.test',15000); INSERT INTO node_plans VALUES(1000,100);")
 sql("INSERT INTO server_grants(server_id,grant_id) VALUES(100,2),(100,3); INSERT INTO node_grants(node_id,grant_id,multiplier_bps,server_id) VALUES(1000,2,15000,100),(1000,3,15000,100);")
 start();device={'grant_id':3,'node_id':1000,'ip':'198.51.100.1'};run=str(uuid.uuid4());hb={'version':'fixture','core_version':'fixture','revision':'','running':True,'error':'','usage':[{'grant_id':2,'node_id':1000,'run_id':run,'upload':101,'download':203,'multiplier_bps':15000}]}
 block=subprocess.Popen(['psql','-h',dsn.hostname,'-p',str(dsn.port or 5432),'-U',urllib.parse.unquote(dsn.username),'-d',dsn.path[1:],'-X','-At'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,env={**env,'PGPASSWORD':urllib.parse.unquote(dsn.password)})
 try:
  block.stdin.write("BEGIN; SELECT id FROM grants WHERE id=2 FOR UPDATE; SELECT 'locked';\n");block.stdin.flush()
  while block.stdout.readline().strip()!='locked':pass
  with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
   heart=pool.submit(call,'heartbeat',hb)
   for _ in range(200):
    if int(sql("SELECT count(*) FROM pg_stat_activity WHERE datname=current_database() AND wait_event_type='Lock' AND query LIKE 'SELECT id,user_id FROM grants%'")):break
    time.sleep(.01)
   else:raise AssertionError(('heartbeat never acquired server lock',heart.result() if heart.done() else 'pending'))
   at=time.perf_counter();result=call('device-admit',device);report['admission_during_heartbeat_ms']=(time.perf_counter()-at)*1000;report['admission_response']=result
   block.stdin.write('ROLLBACK;\n\\q\n');block.stdin.flush();block.wait(timeout=5);assert heart.result()[0]['ok']
 finally:
  if block.poll() is None:block.terminate();block.wait(timeout=5)
 if os.environ.get('ASTRIVA_EXPECT_IMPROVED'):
  assert result[0].get('allowed') is True and report['admission_during_heartbeat_ms']<500,report
 # No duplicated or rounded-away charges across concurrent retries.
 with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:assert all(x[0].get('ok') for x in pool.map(lambda _:call('heartbeat',hb),range(4)))
 assert sql('SELECT upload||\',\'||download FROM grants WHERE id=2')=='151,304'
 assert call('device-admit',device)[0]['allowed'];assert not call('device-admit',{**device,'ip':'198.51.100.2'})[0]['allowed']
 sql("UPDATE grants SET expires_at=now()-interval '1 second' WHERE id=3");assert not call('device-admit',device)[0]['allowed']
 sql("UPDATE grants SET expires_at=now()+interval '1 day',upload=quota_bytes WHERE id=3");assert not call('device-admit',device)[0]['allowed']
 # A rotation holding the row must fence a report that authenticated just before it committed.
 block=subprocess.Popen(['psql','-h',dsn.hostname,'-p',str(dsn.port or 5432),'-U',urllib.parse.unquote(dsn.username),'-d',dsn.path[1:],'-X','-At'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,env={**env,'PGPASSWORD':urllib.parse.unquote(dsn.password)})
 try:
  block.stdin.write("BEGIN; UPDATE servers SET token_hash=decode(repeat('dd',32),'hex') WHERE id=100; SELECT 'locked';\n");block.stdin.flush()
  while block.stdout.readline().strip()!='locked':pass
  with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
   late=pool.submit(call,'heartbeat',{**hb,'usage':[{**hb['usage'][0],'upload':999}]})
   for _ in range(80):
    if int(sql("SELECT count(*) FROM pg_stat_activity WHERE datname=current_database() AND wait_event_type='Lock' AND query LIKE 'SELECT id FROM servers WHERE id=%'")):break
    time.sleep(.01)
   else:raise AssertionError('report did not wait for token rotation')
   block.stdin.write('COMMIT;\n\\q\n');block.stdin.flush();block.wait(timeout=5);assert late.result()[1]==401
 finally:
  if block.poll() is None:block.terminate();block.wait(timeout=5)
 assert sql("SELECT upload||','||download FROM grants WHERE id=2")=='151,304'
 assert call('heartbeat',hb)[1]==401 and call('device-admit',device)[1]==401
 report['concurrent_rotation_fences_old_report']=True
 report.update(duplicate_and_multiplier=True,device_limit=True,expiry_and_quota=True,revoked_token=True,artifact_directory=str(root));print(json.dumps(report));Path(os.environ.get('ASTRIVA_LOAD_REPORT',str(root/'report.json'))).write_text(json.dumps(report,indent=2))
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
