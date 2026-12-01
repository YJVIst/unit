#!/usr/bin/env python3
"""Admission remains isolated when all eight interactive DB connections are busy.
Runs only against the *_test database enforced by api.py. --baseline expects old behavior.
"""
import pathlib,sys,hashlib,concurrent.futures,time
baseline='--baseline' in sys.argv[2:]
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
block=None;pool=None
env['ASTRIVA_AGENT_DB_CONNECTIONS']='16'
try:
 start();a=Client();a.login(email,secret);token='a'*64
 sql("INSERT INTO servers(name,host,ssh_port,fingerprint,token_hash) VALUES('pool-test','192.0.2.1',22,'fixture',decode('"+hashlib.sha256(token.encode()).hexdigest()+"','hex'))")
 pe={**env,'PGPASSWORD':urllib.parse.unquote(dsn.password)}
 block=subprocess.Popen(['psql','-h',dsn.hostname,'-p',str(dsn.port or 5432),'-U',urllib.parse.unquote(dsn.username),'-d',dsn.path[1:],'-X','-At','-v','ON_ERROR_STOP=1'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,env=pe)
 block.stdin.write("BEGIN; LOCK TABLE audit_events IN ACCESS EXCLUSIVE MODE; SELECT 'locked';\n");block.stdin.flush()
 while block.stdout.readline().strip()!='locked':assert block.poll() is None
 pool=concurrent.futures.ThreadPoolExecutor(max_workers=8)
 futures=[pool.submit(a.call,'/admin/audit') for _ in range(8)]
 for _ in range(100):
  blocked=int(sql("SELECT count(*) FROM pg_stat_activity WHERE datname=current_database() AND wait_event_type='Lock' AND query LIKE '%audit_events%' AND pid<>pg_backend_pid()"))
  if blocked==8:break
  time.sleep(.05)
 assert blocked==8,blocked
 at=time.monotonic();result=a.call('/agent/device-admit','POST',{'grant_id':0,'node_id':1,'ip':'192.0.2.1'},500 if baseline else 200,headers={'Authorization':'Bearer '+token})[0];elapsed=time.monotonic()-at
 if baseline:assert elapsed>=4.5;print('REPRODUCED: interactive DB pool saturation makes node admission fail after %.2fs'%elapsed,flush=True)
 else:assert result['allowed'] is False and elapsed<2;print('PASS node admission uses its own pool under eight blocked interactive queries (%.3fs); invalid grant remains denied'%elapsed,flush=True)
 if not baseline:
  block.stdin.write('ROLLBACK;\n\\q\n');block.stdin.flush();block.wait(timeout=10);block=None;pool.shutdown(wait=True);pool=None
  sql("INSERT INTO plans(id,name,duration_days,traffic_bytes) VALUES(100,'fixture',30,1000000); INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain) SELECT 1000,id,'fixture','node.example.test',20443,'node.example.test','acme','node.example.test' FROM servers WHERE name='pool-test'; INSERT INTO node_plans VALUES(1000,100);")
  block=subprocess.Popen(['psql','-h',dsn.hostname,'-p',str(dsn.port or 5432),'-U',urllib.parse.unquote(dsn.username),'-d',dsn.path[1:],'-X','-At','-v','ON_ERROR_STOP=1'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,env=pe)
  block.stdin.write("BEGIN; SELECT id FROM servers WHERE name='pool-test' FOR UPDATE; SELECT 'locked';\n");block.stdin.flush()
  while block.stdout.readline().strip()!='locked':assert block.poll() is None
  pool=concurrent.futures.ThreadPoolExecutor(max_workers=16)
  futures=[pool.submit(a.call,'/agent/heartbeat','POST',{'version':'fixture','core_version':'fixture','revision':'','running':True,'error':'','usage':[]},headers={'Authorization':'Bearer '+token}) for _ in range(16)]
  for _ in range(100):
   blocked=int(sql("SELECT count(*) FROM pg_stat_activity WHERE datname=current_database() AND wait_event_type='Lock' AND query LIKE 'SELECT id FROM servers WHERE id=%' AND pid<>pg_backend_pid()"))
   if blocked==16:break
   time.sleep(.05)
  assert blocked==16,blocked
  at=time.monotonic();result=a.call('/agent/device-admit','POST',{'grant_id':0,'node_id':1000,'ip':'192.0.2.1'},headers={'Authorization':'Bearer '+token})[0];elapsed=time.monotonic()-at
  assert result['allowed'] is False and elapsed<2
  block.stdin.write('ROLLBACK;\n\\q\n');block.stdin.flush();block.wait(timeout=10);block=None
  for future in futures:assert future.result()[0]['ok']
  print('PASS dedicated admission also remains responsive with all sixteen reporting connections blocked (%.3fs)'%elapsed,flush=True)
finally:
 if block and block.poll() is None:block.stdin.write('ROLLBACK;\n\\q\n');block.stdin.flush();block.wait(timeout=10)
 if pool:pool.shutdown(wait=True)
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
