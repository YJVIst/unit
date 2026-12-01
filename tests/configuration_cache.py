#!/usr/bin/env python3
"""Real DB/HTTP cache invalidation, expiry and concurrent configuration generation."""
import pathlib,sys,hashlib,uuid,concurrent.futures
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
token='a'*64
headers={'Authorization':'Bearer '+token}
def seal(v):
 nonce=os.urandom(12);return 'v1:'+nonce.hex()+':'+AESGCM(bytes.fromhex(env['ASTRIVA_DATA_KEY'])).encrypt(nonce,v.encode(),None).hex()
def config(status=200,extra=None):return Client().call('/agent/config',status=status,headers={**headers,**(extra or {})})[0]
def clear_rate():sql('DELETE FROM rate_limits')
def users():return config()['nodes'][0]['users']
try:
 sql("INSERT INTO users(id,email,name,password_hash) VALUES(2,'cache@example.test','fixture',(SELECT password_hash FROM users WHERE id=1)); INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit) VALUES(100,'fixture',30,1000000,3); INSERT INTO grants(id,user_id,plan_id,quota_bytes,expires_at) VALUES(200,2,100,1000000,now()+interval '1 day');")
 password=str(uuid.uuid4());sub='d'*64
 sql(f"INSERT INTO proxy_credentials(user_id,password,token,token_hash) VALUES(2,'{seal(password)}','{seal(sub)}',decode('{hashlib.sha256(sub.encode()).hexdigest()}','hex')); INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES(100,'server','192.0.2.1',22,'fixture',decode('{hashlib.sha256(token.encode()).hexdigest()}','hex')); INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain) VALUES(1000,100,'node','node.example.test',20443,'node.example.test','acme','node.example.test'); INSERT INTO node_plans VALUES(1000,100);")
 start()
 with concurrent.futures.ThreadPoolExecutor(max_workers=12) as pool:items=list(pool.map(lambda _:config(),range(12)))
 assert len({x['revision'] for x in items})==1
 assert items[0]['nodes'][0]['users'][0]['password']==password
 assert config(304,{'If-None-Match':items[0]['revision']})=={}
 passed('simultaneous cold requests return the same complete configuration and matching 304 response')
 for change,restore in [
  ('UPDATE users SET enabled=false WHERE id=2','UPDATE users SET enabled=true WHERE id=2'),
  ('UPDATE grants SET upload=quota_bytes WHERE id=200','UPDATE grants SET upload=0 WHERE id=200'),
  ('UPDATE grants SET enabled=false WHERE id=200','UPDATE grants SET enabled=true WHERE id=200'),
  ('UPDATE plans SET enabled=false WHERE id=100','UPDATE plans SET enabled=true WHERE id=100'),
  ('DELETE FROM node_plans WHERE node_id=1000','INSERT INTO node_plans VALUES(1000,100)'),
 ]:
  clear_rate();assert users();sql(change);assert not users();sql(restore);assert users()
 passed('warm cached configurations invalidate on user, quota, grant, plan and node binding changes')
 clear_rate();sql('UPDATE nodes SET enabled=false WHERE id=1000');assert config()['nodes']==[]
 sql('UPDATE nodes SET enabled=true,multiplier_bps=3333 WHERE id=1000');assert config()['nodes'][0]['multiplier_bps']==3333
 new_password=str(uuid.uuid4());sql(f"UPDATE proxy_credentials SET password='{seal(new_password)}' WHERE user_id=2");assert users()[0]['password']==new_password
 sql("INSERT INTO access_rules(name,kind,values,enabled,node_ids) VALUES('block','port','[\"22\"]',true,ARRAY[1000]::bigint[])")
 assert config()['nodes'][0]['rules']==[{'kind':'port','values':['22']}]
 passed('node state, multiplier, password rotation and access rules refresh immediately')
 clear_rate();sql("UPDATE grants SET expires_at=now()+interval '3 seconds' WHERE id=200")
 before=config();assert before['nodes'][0]['users'];expiry=before['nodes'][0]['users'][0]['expires_at']
 time.sleep(max(0,expiry-time.time())+1.05)
 # No explicit mutation/NOTIFY at expiry: cached authorization must not survive the clock.
 assert not users()
 passed('clock-based expiry evicts cached users without requiring a configuration notification')
 sql("UPDATE grants SET expires_at=now()+interval '1 day' WHERE id=200");assert users()
 sql('UPDATE servers SET enabled=false WHERE id=100');config(401)
 sql('UPDATE servers SET enabled=true WHERE id=100');assert users()
 sql("UPDATE servers SET token_hash=decode(repeat('00',32),'hex') WHERE id=100");config(401)
 passed('server disable and token rotation reject requests even when a payload is cached')
 # Re-enable with the original token for durable duplicate accounting verification.
 sql(f"UPDATE servers SET token_hash=decode('{hashlib.sha256(token.encode()).hexdigest()}','hex') WHERE id=100");clear_rate();config()
 run=str(uuid.uuid4());hb={'version':'0.8.0','core_version':'fixture','revision':'','running':True,'error':'','usage':[{'run_id':run,'grant_id':200,'node_id':1000,'multiplier_bps':3333,'upload':7,'download':11}]}
 def heartbeat():Client().call('/agent/heartbeat','POST',hb,headers=headers)
 heartbeat();before=sql('SELECT xmin::text||\',\'||upload||\',\'||download FROM usage_cursors')
 heartbeat();assert sql('SELECT xmin::text||\',\'||upload||\',\'||download FROM usage_cursors')==before
 hb['usage'][0]['upload']=1;hb['usage'][0]['download']=2;heartbeat();assert sql('SELECT xmin::text||\',\'||upload||\',\'||download FROM usage_cursors')==before
 assert sql("SELECT upload||','||download FROM grants WHERE id=200")=='2,3'
 assert sql("SELECT upload||','||download FROM daily_usage")=='7,11'
 passed('duplicate and older counters are acknowledged without rewriting cursor tuples; fractional charges remain exact')
 print('Configuration/accounting checks:',len(checks),'Artifacts:',root,flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
