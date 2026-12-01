#!/usr/bin/env python3
"""Isolated comparative probe: user-lock convoy, rejected-batch cost and WSS burst.
Uses *_test only; does not require or contact production nodes.
"""
import pathlib,sys,hashlib,statistics,asyncio,concurrent.futures
import aiohttp
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
token='a'*64
headers={'Authorization':'Bearer '+token}
def device(uid):return {'grant_id':uid,'node_id':1000,'ip':'198.51.100.1'}
def request(path,body):return Client().call('/agent/'+path,'POST',body,headers=headers)[0]
report={}
try:
 sql("INSERT INTO users(id,email,name,password_hash) SELECT i,'latency'||i||'@example.test','fixture',(SELECT password_hash FROM users WHERE id=1) FROM generate_series(2,501)i; INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit) VALUES(100,'fixture',30,1000000,0); INSERT INTO grants(id,user_id,plan_id,quota_bytes,expires_at) SELECT i,i,100,1000000,now()+interval '1 day' FROM generate_series(2,501)i;")
 sql(f"INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES(100,'fixture','192.0.2.1',22,'fixture',decode('{hashlib.sha256(token.encode()).hexdigest()}','hex')); INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain) VALUES(1000,100,'node','node.example.test',20443,'node.example.test','acme','node.example.test'); INSERT INTO node_plans VALUES(1000,100);")
 start();samples=[]
 for _ in range(5):
  block=subprocess.Popen(['psql','-h',dsn.hostname,'-p',str(dsn.port or 5432),'-U',urllib.parse.unquote(dsn.username),'-d',dsn.path[1:],'-X','-At'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,env={**env,'PGPASSWORD':urllib.parse.unquote(dsn.password)})
  try:
   block.stdin.write("BEGIN; SELECT pg_advisory_xact_lock(-3); SELECT 'locked';\n");block.stdin.flush()
   while block.stdout.readline().strip()!='locked':pass
   with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
    batch=pool.submit(request,'devices',{'devices':[device(2),device(3)]})
    # Wait for the actual blocked SQL operation, not only a fixed wall-clock sleep.
    for _poll in range(100):
     if int(sql("SELECT count(*) FROM pg_stat_activity WHERE datname=current_database() AND wait_event='advisory'")):break
     time.sleep(.01)
    else:raise AssertionError('batch never reached user-lock wait')
    def release():
     time.sleep(.6);block.stdin.write('ROLLBACK;\n\\q\n');block.stdin.flush();block.wait(timeout=5)
    released=pool.submit(release)
    at=time.perf_counter();assert request('device-admit',device(2))['allowed'];samples.append((time.perf_counter()-at)*1000)
    assert batch.result()['denied']==[];released.result()
  finally:
   if block.poll() is None:block.terminate();block.wait(timeout=5)
 report['unrelated_user_during_lock_ms']=samples
 # Invalid/expired entries must not become an application-level N-round-trip fallback.
 sql("UPDATE grants SET expires_at=now()-interval '1 second' WHERE id>=3")
 samples=[]
 for _ in range(5):
  at=time.perf_counter();v=request('devices',{'devices':[device(i) for i in range(2,502)]});samples.append((time.perf_counter()-at)*1000);assert len(v['denied'])==499
 report['500_devices_499_expired_ms']=samples
 async def bursts():
  from agent_channels_client import Lane
  statuses={};latencies=[]
  async with aiohttp.ClientSession() as c:
   ws=await c.ws_connect(origin+'/api/agent/channel/admission',headers=headers);lane=Lane(ws)
   try:
    for _ in range(10):
     async def one():
      at=time.perf_counter();r=await lane.call('admit',device(2));latencies.append((time.perf_counter()-at)*1000);statuses[str(r['status'])]=statuses.get(str(r['status']),0)+1
     await asyncio.gather(*(one() for _ in range(32)))
     await asyncio.sleep(.02)
   finally:await lane.close()
  report['burst32_statuses']=statuses;report['burst32_p95_ms']=sorted(latencies)[int(len(latencies)*.95)];report['burst32_max_ms']=max(latencies)
 asyncio.run(bursts())
 a=Client();a.login(email,secret);report['diagnostics']=a.call('/admin/communications')[0]['controller']
 report['artifact_directory']=str(root)
 if os.environ.get('ASTRIVA_EXPECT_IMPROVED'):
  assert max(report['unrelated_user_during_lock_ms'])<200,report
  assert report['burst32_statuses']=={'200':320},report['burst32_statuses']
 print(json.dumps(report),flush=True)
 pathlib.Path(os.environ.get('ASTRIVA_LOAD_REPORT',str(root/'latency.json'))).write_text(json.dumps(report,indent=2))
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
