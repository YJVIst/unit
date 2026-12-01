#!/usr/bin/env python3
"""Bounded WSS overload is diagnosed and recovers without weakening admission."""
import pathlib,sys,hashlib,asyncio
import aiohttp
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
token='a'*64;block=None
try:
 sql("INSERT INTO users(id,email,name,password_hash) VALUES(2,'pressure@example.test','fixture',(SELECT password_hash FROM users WHERE id=1)); INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit) VALUES(100,'fixture',30,1000000,1); INSERT INTO grants(id,user_id,plan_id,quota_bytes,expires_at) VALUES(200,2,100,1000000,now()+interval '1 day');")
 sql(f"INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES(100,'fixture','192.0.2.1',22,'fixture',decode('{hashlib.sha256(token.encode()).hexdigest()}','hex')); INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain) VALUES(1000,100,'node','node.example.test',20443,'node.example.test','acme','node.example.test'); INSERT INTO node_plans VALUES(1000,100);")
 start()
 block=subprocess.Popen(['psql','-h',dsn.hostname,'-p',str(dsn.port or 5432),'-U',urllib.parse.unquote(dsn.username),'-d',dsn.path[1:],'-X','-At'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,env={**env,'PGPASSWORD':urllib.parse.unquote(dsn.password)})
 block.stdin.write("BEGIN; SELECT pg_advisory_xact_lock(-2); SELECT 'locked';\n");block.stdin.flush()
 while block.stdout.readline().strip()!='locked':pass
 async def run():
  from agent_channels_client import Lane
  async with aiohttp.ClientSession() as c:
   lane=Lane(await c.ws_connect(origin+'/api/agent/channel/admission',headers={'Authorization':'Bearer '+token}))
   tasks=[]
   try:
    d={'grant_id':200,'node_id':1000,'ip':'203.0.113.1'}
    tasks=[asyncio.create_task(lane.call('admit',d)) for _ in range(33)]
    done,pending=await asyncio.wait(tasks,timeout=.4,return_when=asyncio.FIRST_COMPLETED)
    assert done and all(t.result()['status']==503 for t in done),[t.result() for t in done]
    block.stdin.write('ROLLBACK;\n\\q\n');block.stdin.flush()
    results=await asyncio.wait_for(asyncio.gather(*tasks),5)
    assert sum(r['status']==503 for r in results)==1,results
    assert sum(r['status']==200 and r['body']['allowed'] for r in results)==32
    assert (await lane.call('admit',d))['body']['allowed']
    passed('33 concurrent requests: execution cap rejects exactly one; 32 valid requests complete and channel recovers')
    # A replacement connection fences the old registration without removing itself.
    new=Lane(await c.ws_connect(origin+'/api/agent/channel/admission',headers={'Authorization':'Bearer '+token}))
    await asyncio.wait_for(lane.reader,3)
    assert (await new.call('admit',d))['body']['allowed']
    sql('UPDATE grants SET upload=quota_bytes WHERE id=200')
    assert not (await new.call('admit',d))['body']['allowed']
    await new.close()
    passed('replacement session survives old-session cleanup; exhausted quota still denies admission')
   finally:
    for t in tasks:
     if not t.done():t.cancel()
    await lane.close()
 asyncio.run(run())
 a=Client();a.login(email,secret);v=a.call('/admin/communications')[0]['controller']
 assert any(e.get('reason')=='pending_limit' for e in v['errors']),v['errors']
 assert v['diagnostics']['operations'][0]['denied']==1
 assert v['diagnostics']['operations'][0]['phases']['pool']['count']>0
 assert v['diagnostics']['operations'][3]['phases']['socket_send']['count']>0
 assert sql("SELECT count(DISTINCT ip) FROM online_devices WHERE user_id=2 AND admitted")=='1'
 passed('bounded diagnostics distinguish busy rejection, pool/SQL timing, socket sending and genuine entitlement denial')
 print('Artifacts:',root,flush=True)
finally:
 if block and block.poll() is None:block.terminate();block.wait(timeout=5)
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
