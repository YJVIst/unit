#!/usr/bin/env python3
"""Configuration reconnect/HTTP fallback comparison. Isolated *_test database only."""
import pathlib,sys,hashlib,uuid,concurrent.futures,statistics
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
users_count=int(os.environ.get('ASTRIVA_LOAD_USER_COUNT','1000'));nodes_count=int(os.environ.get('ASTRIVA_LOAD_NODE_COUNT','2'));parallel=int(os.environ.get('ASTRIVA_LOAD_PARALLEL','12'));rounds=int(os.environ.get('ASTRIVA_LOAD_ROUNDS','10'))
assert 1<=users_count<=10000 and 1<=nodes_count<=1000 and 1<=parallel<=24 and 1<=rounds<=100

def seal(v):
 nonce=os.urandom(12);return 'v1:'+nonce.hex()+':'+AESGCM(bytes.fromhex(env['ASTRIVA_DATA_KEY'])).encrypt(nonce,v.encode(),None).hex()
try:
 sql(f"INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit) VALUES(100,'fixture',30,1000000000,3); INSERT INTO users(id,email,name,password_hash) SELECT i,'config'||i||'@example.test','fixture',(SELECT password_hash FROM users WHERE id=1) FROM generate_series(2,{users_count+1})i; INSERT INTO grants(id,user_id,plan_id,quota_bytes,expires_at) SELECT i,i,100,1000000000,now()+interval '1 day' FROM generate_series(2,{users_count+1})i;")
 values=[]
 for uid in range(2,users_count+2):
  t=uuid.uuid4().hex+uuid.uuid4().hex;values.append(f"({uid},'{seal(str(uuid.uuid4()))}','{seal(t)}',decode('{hashlib.sha256(t.encode()).hexdigest()}','hex'))")
 sql('INSERT INTO proxy_credentials(user_id,password,token,token_hash) VALUES'+','.join(values))
 token='a'*64
 sql(f"INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES(100,'server','192.0.2.1',22,'fixture',decode('{hashlib.sha256(token.encode()).hexdigest()}','hex')); INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain) SELECT i,100,'node','node.example.test',i+20000,'node.example.test','acme','node.example.test' FROM generate_series(1000,{999+nodes_count})i; INSERT INTO node_plans SELECT i,100 FROM generate_series(1000,{999+nodes_count})i; ANALYZE;")
 start();samples=[];revisions=set()
 def call(_):
  at=time.perf_counter();v=Client().call('/agent/config',headers={'Authorization':'Bearer '+token})[0]
  assert len(v['nodes'])==nodes_count and all(len(n['users'])==users_count for n in v['nodes'])
  return time.perf_counter()-at,v['revision']
 has_stats=sql("SELECT EXISTS(SELECT 1 FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace WHERE n.nspname='perf' AND c.relname='pg_stat_statements' AND has_schema_privilege(n.oid,'USAGE') AND has_table_privilege(c.oid,'SELECT'))")=='t'
 def queries():return int(sql("SELECT COALESCE(sum(calls),0) FROM perf.pg_stat_statements WHERE dbid=(SELECT oid FROM pg_database WHERE datname=current_database()) AND query LIKE 'SELECT g.id,g.user_id,%FROM grants g JOIN users%'") or 0) if has_stats else None
 before=queries();at=time.monotonic()
 for _ in range(rounds):
  sql('DELETE FROM rate_limits')
  with concurrent.futures.ThreadPoolExecutor(max_workers=parallel) as pool:
   for elapsed,revision in pool.map(call,range(parallel)):samples.append(elapsed);revisions.add(revision)
 assert len(revisions)==1
 samples.sort();report={'requests':len(samples),'users_per_node':users_count,'nodes':nodes_count,'parallel_requests':parallel,'cache_mib':env.get('ASTRIVA_CONFIG_CACHE_MIB','default'),'wall_seconds':round(time.monotonic()-at,3),'p50_ms':round(statistics.median(samples)*1000,2),'p95_ms':round(samples[int((len(samples)-1)*.95)]*1000,2),'credential_queries':queries()-before if has_stats else None,'memory':[l for l in pathlib.Path(f'/proc/{process.pid}/status').read_text().splitlines() if l.startswith(('VmRSS:','VmHWM:','Threads:'))],'artifacts':str(root)}
 pathlib.Path(os.environ['ASTRIVA_LOAD_REPORT']).write_text(json.dumps(report,indent=2));print(json.dumps(report),flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
