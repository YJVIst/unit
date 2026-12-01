#!/usr/bin/env python3
"""Fast lease renewal preserves authorization, global limits and client IP identity."""
import pathlib,sys,hashlib,concurrent.futures
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
tokens=['a'*64,'b'*64]
def d(ip,g=200,n=1000):return {'grant_id':g,'node_id':n,'ip':ip}
def call(path,payload,i=0,status=200):return Client().call('/agent/'+path,'POST',payload,status,headers={'Authorization':'Bearer '+tokens[i]})[0]
def snapshot(items,i=0):return call('devices',{'devices':items},i)['denied']
try:
 sql("INSERT INTO users(id,email,name,password_hash) SELECT i,'devices'||i||'@example.test','fixture',(SELECT password_hash FROM users WHERE id=1) FROM generate_series(2,3)i; INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit) VALUES(100,'fixture',30,1000000,1); INSERT INTO grants(id,user_id,plan_id,quota_bytes,expires_at) VALUES(200,2,100,1000000,now()+interval '1 day'),(201,3,100,1000000,now()+interval '1 day');")
 for i,t in enumerate(tokens):sql(f"INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES({100+i},'server','192.0.2.{i+1}',22,'fixture',decode('{hashlib.sha256(t.encode()).hexdigest()}','hex')); INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain) VALUES({1000+i},{100+i},'node','node.example.test',20443,'node.example.test','acme','node.example.test'); INSERT INTO node_plans VALUES({1000+i},100);")
 start()
 assert call('device-admit',d('198.51.100.1'))['allowed']
 before=sql('SELECT last_seen FROM online_devices WHERE user_id=2')
 assert snapshot([d('198.51.100.1'),d('::ffff:198.51.100.1')])==[]
 assert sql('SELECT last_seen FROM online_devices WHERE user_id=2')!=before
 assert sql('SELECT count(*) FROM online_devices WHERE user_id=2')=='1'
 assert snapshot([d('198.51.100.1',n=1001)],1)==[]
 assert len(snapshot([d('198.51.100.2')]))==1
 assert len(snapshot([d('198.51.100.1',n=1001)]))==1
 passed('existing leases renew in a batch; mapped IPv4 deduplicates; same IP works across nodes; foreign node and extra IP remain denied')
 for query,restore in [
  ('UPDATE users SET enabled=false WHERE id=2','UPDATE users SET enabled=true WHERE id=2'),
  ('UPDATE grants SET upload=quota_bytes WHERE id=200','UPDATE grants SET upload=0 WHERE id=200'),
  ("UPDATE grants SET expires_at=now()-interval '1 second' WHERE id=200","UPDATE grants SET expires_at=now()+interval '1 day' WHERE id=200"),
  ('UPDATE grants SET enabled=false WHERE id=200','UPDATE grants SET enabled=true WHERE id=200'),
  ('UPDATE plans SET enabled=false WHERE id=100','UPDATE plans SET enabled=true WHERE id=100'),
  ('UPDATE nodes SET enabled=false WHERE id=1000','UPDATE nodes SET enabled=true WHERE id=1000'),
  ('DELETE FROM node_plans WHERE node_id=1000','INSERT INTO node_plans VALUES(1000,100)'),
 ]:
  sql(query);before=sql('SELECT last_seen FROM online_devices WHERE server_id=100 AND user_id=2')
  assert snapshot([d('::ffff:198.51.100.1')])==[{'grant_id':200,'ip':'::ffff:198.51.100.1'}]
  assert sql('SELECT last_seen FROM online_devices WHERE server_id=100 AND user_id=2')==before
  sql(restore)
 passed('revoked, expired, exhausted, disabled and unbound authorization cannot renew; denial preserves the exact client source-IP spelling')
 sql('UPDATE users SET device_limit=3 WHERE id=2')
 assert snapshot([d('198.51.100.2'),d('198.51.100.3')])==[]
 sql('UPDATE users SET device_limit=1 WHERE id=2')
 assert len(snapshot([d('198.51.100.'+str(i)) for i in range(1,4)]))==2
 assert sql("SELECT count(DISTINCT ip) FROM online_devices WHERE user_id=2 AND admitted AND last_seen>now()-interval '15 seconds'")=='1'
 sql("UPDATE online_devices SET last_seen=now()-interval '16 seconds' WHERE user_id=2")
 assert snapshot([d('198.51.100.4')])==[]
 sql('UPDATE users SET device_limit=0 WHERE id=2')
 assert snapshot([d('198.51.100.'+str(i)) for i in range(5,10)])==[]
 call('devices',{'devices':[d('198.51.100.10'),d('not-an-ip')]},status=400)
 assert sql("SELECT count(*) FROM online_devices WHERE ip='198.51.100.10'")=='0'
 passed('lowered and unlimited device caps, expired leases and invalid batch input preserve their expected behavior')
 sql('UPDATE users SET device_limit=3 WHERE id=3')
 def race(i):
  if i%2:return snapshot([d('203.0.113.'+str(i+1),201,1000+i%2)],i%2)==[]
  return call('device-admit',d('203.0.113.'+str(i+1),201,1000),0)['allowed']
 with concurrent.futures.ThreadPoolExecutor(max_workers=16) as pool:results=list(pool.map(race,range(64)))
 assert sum(results)==3
 assert sql("SELECT count(DISTINCT ip) FROM online_devices WHERE user_id=3 AND admitted AND last_seen>now()-interval '15 seconds'")=='3'
 passed('concurrent snapshots and new admissions across two servers share the same per-user cap without over-admission')
 # A request already waiting inside the database must observe committed revocation after its lock wait.
 sql('DELETE FROM online_devices WHERE user_id=3; UPDATE users SET device_limit=0 WHERE id=3')
 pe={**env,'PGPASSWORD':urllib.parse.unquote(dsn.password)}
 block=subprocess.Popen(['psql','-h',dsn.hostname,'-p',str(dsn.port or 5432),'-U',urllib.parse.unquote(dsn.username),'-d',dsn.path[1:],'-X','-At'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,env=pe)
 try:
  block.stdin.write("BEGIN; SELECT pg_advisory_xact_lock(-3); SELECT 'locked';\n");block.stdin.flush()
  while block.stdout.readline().strip()!='locked':pass
  with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
   pending=pool.submit(call,'device-admit',d('198.51.100.200',201,1000))
   time.sleep(.15);sql("UPDATE grants SET expires_at=now()-interval '1 second' WHERE id=201")
   block.stdin.write('ROLLBACK;\n\\q\n');block.stdin.flush();block.wait(timeout=5)
   assert pending.result()['allowed'] is False
  passed('an admission waiting for a user lock rechecks committed expiry instead of retaining the statement-start entitlement')
 finally:
  if block.poll() is None:block.terminate();block.wait(timeout=5)
 # A full snapshot uses the same post-lock eligibility rules as individual requests.
 sql("UPDATE grants SET expires_at=now()+interval '1 day' WHERE id=201")
 block=subprocess.Popen(['psql','-h',dsn.hostname,'-p',str(dsn.port or 5432),'-U',urllib.parse.unquote(dsn.username),'-d',dsn.path[1:],'-X','-At'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,env=pe)
 try:
  block.stdin.write("BEGIN; SELECT pg_advisory_xact_lock(-3); SELECT 'locked';\n");block.stdin.flush()
  while block.stdout.readline().strip()!='locked':pass
  with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
   pending=pool.submit(snapshot,[d('198.51.100.201',201,1000)])
   time.sleep(.15);sql("UPDATE servers SET enabled=false WHERE id=100")
   block.stdin.write('ROLLBACK;\n\\q\n');block.stdin.flush();block.wait(timeout=5)
   assert pending.result()==[{'grant_id':201,'ip':'198.51.100.201'}]
  assert sql("SELECT count(*) FROM online_devices WHERE user_id=3")=='0'
  passed('batch admission waiting on a lock rechecks server revocation and creates no lease')
 finally:
  if block.poll() is None:block.terminate();block.wait(timeout=5)
 sql("UPDATE servers SET enabled=true WHERE id=100; UPDATE grants SET expires_at=now()+interval '1 day' WHERE id=201; UPDATE users SET device_limit=0 WHERE id=3")
 assert snapshot([d('203.0.113.77',201,1000)]*5000)==[]
 assert sql("SELECT count(*) FROM online_devices WHERE server_id=100 AND user_id=3 AND ip='203.0.113.77'")=='1'
 sql('UPDATE grants SET download=quota_bytes WHERE id=201')
 denied=snapshot([d('::ffff:203.0.113.77',201,1000)]*5000)
 assert len(denied)==5000 and all(x['ip']=='::ffff:203.0.113.77' for x in denied)
 call('devices',{'devices':[d('203.0.113.77',201,1000)]*5001},status=400)
 passed('5000-entry chunk boundaries preserve deduplication, exact denial identity and exhausted-quota protection; oversized batch rejected')
 print('Device snapshot checks:',len(checks),'Artifacts:',root,flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
