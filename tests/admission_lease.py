#!/usr/bin/env python3
"""Real isolated PostgreSQL: bounded admission TTL and policy-only WSS fences."""
import asyncio,hashlib,pathlib
import aiohttp
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
token='a'*64
try:
 sql("INSERT INTO users(id,email,name,password_hash) VALUES(2,'lease@example.test','fixture',(SELECT password_hash FROM users WHERE id=1)); INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit) VALUES(100,'fixture',30,1000000,2); INSERT INTO grants(id,user_id,plan_id,quota_bytes,expires_at) VALUES(200,2,100,1000000,now()+interval '1 day')")
 sql(f"INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES(100,'fixture','192.0.2.1',22,'fixture',decode('{hashlib.sha256(token.encode()).hexdigest()}','hex')); INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain) VALUES(1000,100,'fixture','node.example.test',20443,'node.example.test','acme','node.example.test'); INSERT INTO node_plans VALUES(1000,100)")
 start()
 def admit(ip='203.0.113.1'):
  return Client().call('/agent/device-admit','POST',dict(node_id=1000,grant_id=200,ip=ip),headers={'Authorization':'Bearer '+token})[0]
 v=admit();assert v['allowed'] and v['cache_ttl_ms']==1000,v
 assert admit('203.0.113.2')['allowed'];v=admit('203.0.113.3');assert not v['allowed'] and v['cache_ttl_ms']==0
 sql("UPDATE grants SET expires_at=clock_timestamp()+interval '800 milliseconds' WHERE id=200")
 v=admit();assert v['allowed'] and 0<v['cache_ttl_ms']<800,v
 time.sleep(.85);v=admit();assert not v['allowed'] and v['cache_ttl_ms']==0
 sql("UPDATE grants SET expires_at=now()+interval '1 day',upload=quota_bytes WHERE id=200")
 v=admit();assert not v['allowed'] and v['cache_ttl_ms']==0
 sql('UPDATE grants SET upload=0 WHERE id=200')
 passed('controller TTL is at most one second, capped by grant expiry; quota exhaustion and device denial carry no lease')
 async def check():
  async with aiohttp.ClientSession() as c:
   async with c.ws_connect(origin+'/api/agent/channel/control',headers={'Authorization':'Bearer '+token}) as ws:
    async def config():
     while True:
      m=await asyncio.wait_for(ws.receive(),8)
      if m.type==aiohttp.WSMsgType.TEXT:
       v=m.json()
       if v.get('event')=='config':return v
    first=await config();assert first['status']==200 and first['authorization_epoch']
    # No proxy credentials in fixture: users remain empty, so config hash stays
    # the same. Changing only the device policy MUST still invalidate leases.
    sql('UPDATE users SET device_limit=1 WHERE id=2')
    second=await config();assert second['revision']==first['revision']
    assert second['authorization_epoch']!=first['authorization_epoch']
    sql('UPDATE servers SET enabled=false WHERE id=100')
    third=await config();assert third['status'] in (401,403)
 asyncio.run(check())
 passed('device-limit edits fence local leases even when config content hash is unchanged; server revocation is still pushed')
 print('Artifacts:',root,flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
