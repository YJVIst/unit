#!/usr/bin/env python3
"""1,000 servers, 1,500 nodes, 10,000 active users. Requires aiohttp/cryptography.
Guarded *_test PostgreSQL fixture only; no real nodes, emails or external traffic.
The paced phase models 3-second agent ticks, not just a finite request burst.
"""
import pathlib,sys,hashlib,uuid,asyncio,time,statistics,collections
import aiohttp
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
FLEET=1000;USERS=10000;NODES=1500;DURATION=int(os.environ.get('ASTRIVA_LOAD_SECONDS','18'))
report={'servers':FLEET,'nodes':NODES,'active_users':USERS,'tick_seconds':3,'paced_seconds':DURATION,'cpu_count':os.cpu_count(),'measurements':{},'errors':{},'pool_settings':{k:env.get(k,'default') for k in ['ASTRIVA_DB_CONNECTIONS','ASTRIVA_AGENT_DB_CONNECTIONS','ASTRIVA_ADMISSION_DB_CONNECTIONS']}}
tokens=[uuid.uuid4().hex+uuid.uuid4().hex for _ in range(FLEET)];runs=[str(uuid.uuid4()) for _ in tokens];revisions=['']*FLEET;counters=[0]*FLEET;samples=collections.defaultdict(list);errors=collections.Counter()
def seal(value):
 nonce=os.urandom(12);return 'v1:'+nonce.hex()+':'+AESGCM(bytes.fromhex(env['ASTRIVA_DATA_KEY'])).encrypt(nonce,value.encode(),None).hex()
def measurement(name,values):
 values=sorted(values);return {'requests':len(values),'p50_ms':round(statistics.median(values)*1000,2),'p95_ms':round(values[int((len(values)-1)*.95)]*1000,2),'p99_ms':round(values[int((len(values)-1)*.99)]*1000,2),'max_ms':round(max(values)*1000,2)} if values else {}
def body(i,k):
 return {'version':'0.7.1','core_version':'fixture','revision':revisions[i],'running':True,'error':'','usage':[{'run_id':runs[i],'grant_id':30000+i*10+j,'node_id':20000+i,'multiplier_bps':10000,'upload':k*101,'download':k*203} for j in range(10)]}
def devices(i):return {'devices':[{'grant_id':30000+i*10+j,'node_id':20000+i,'ip':f'203.0.{i//250}.{i%250+1}'} for j in range(10)]}
async def workload():
 connector=aiohttp.TCPConnector(limit=0)
 async with aiohttp.ClientSession(connector=connector) as client:
  async def call(i,path,data=None,strict=True,timeout=8,label=None):
   at=time.perf_counter();headers={'Authorization':'Bearer '+tokens[i]}
   if path=='config' and revisions[i]:headers['If-None-Match']=revisions[i]
   try:
    async with client.request('GET' if data is None else 'POST',origin+'/api/agent/'+path,headers=headers,json=data,timeout=aiohttp.ClientTimeout(total=timeout)) as r:
     raw=await r.read()
     if r.status not in [200,304]:raise RuntimeError('HTTP '+str(r.status))
     value=json.loads(raw) if raw else {}
     if path=='config' and r.status==200:revisions[i]=value['revision']
     if path=='devices' and value.get('denied'):raise RuntimeError('unexpected device denial')
     if path=='device-admit' and value.get('allowed') is not True:raise RuntimeError('unexpected admission denial')
     return value
   except Exception as e:
    errors[path+':'+(str(e) if isinstance(e,RuntimeError) else type(e).__name__)]+=1
    if strict:raise
   finally:samples[label or path].append(time.perf_counter()-at)
  sem=asyncio.Semaphore(64)
  async def warm(i):
   async with sem:await call(i,'config',timeout=60,label='initial_config')
  at=time.perf_counter();await asyncio.gather(*(warm(i) for i in range(FLEET)));report['initial_config_seconds']=round(time.perf_counter()-at,3)
  print('initial_config',report['initial_config_seconds'],flush=True)
  async def seed(i):
   async with sem:await call(i,'devices',devices(i),timeout=30,label='initial_devices')
  at=time.perf_counter();await asyncio.gather(*(seed(i) for i in range(FLEET)));report['initial_devices_seconds']=round(time.perf_counter()-at,3)
  print('initial_devices',report['initial_devices_seconds'],flush=True)
  start_at=time.monotonic();cycles=[]
  async def actor(i):
   due=start_at+3*i/FLEET
   while due<start_at+DURATION:
    await asyncio.sleep(max(0,due-time.monotonic()));at=time.perf_counter();counters[i]+=1
    await call(i,'devices',devices(i),strict=False)
    await call(i,'heartbeat',body(i,counters[i]),strict=False)
    await call(i,'config',strict=False)
    # One new stream per server/tick exercises online-user admission alongside reporting.
    await call(i,'device-admit',devices(i)['devices'][counters[i]%10],strict=False,timeout=2.5)
    cycles.append(time.perf_counter()-at)
    due+=3
    if due<time.monotonic():due+=3*int((time.monotonic()-due)//3)
  await asyncio.gather(*(actor(i) for i in range(FLEET)))
  report['paced_actual_seconds']=round(time.monotonic()-start_at,3);report['completed_cycles']=len(cycles);report['cycle']=measurement('cycle',cycles);report['minimum_cycles_per_server']=min(counters);report['expected_cycles_per_server']=DURATION//3
  # Final idempotent retry flushes the highest cumulative counters, then an older report.
  async def flush(i):
   async with sem:
    await call(i,'heartbeat',body(i,counters[i]),timeout=30,label='flush')
    await call(i,'heartbeat',body(i,max(0,counters[i]-1)),timeout=30,label='flush_old')
  await asyncio.gather(*(flush(i) for i in range(FLEET)))
try:
 values=','.join(f"({10000+i},'load-server-{i}','198.18.{i//250}.{i%250+1}',22,'fixture',decode('{hashlib.sha256(t.encode()).hexdigest()}','hex'))" for i,t in enumerate(tokens));sql('INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES'+values)
 sql("INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit) SELECT 100+i,'load-plan-'||i,30,1099511627776,3 FROM generate_series(0,24)i; INSERT INTO users(id,email,name,password_hash) SELECT 30000+i,'load'||i||'@example.test','load-user-'||i,(SELECT password_hash FROM users WHERE id=1) FROM generate_series(0,9999)i; INSERT INTO grants(id,user_id,plan_id,quota_bytes,expires_at) SELECT id,id,100+((id-30000)/10)%25,1099511627776,now()+interval '30 days' FROM users WHERE id BETWEEN 30000 AND 39999;")
 values=[]
 for i in range(USERS):
  t=uuid.uuid4().hex+uuid.uuid4().hex;values.append(f"({30000+i},'{seal(str(uuid.uuid4()))}','{seal(t)}',decode('{hashlib.sha256(t.encode()).hexdigest()}','hex'))")
 sql('INSERT INTO proxy_credentials(user_id,password,token,token_hash) VALUES'+','.join(values))
 sql("INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain,acme_email) SELECT 20000+i,10000+i%1000,'load-node-'||i,'node.example.test',20443+i/1000,'node.example.test','acme','node.example.test','acme@example.test' FROM generate_series(0,1499)i; INSERT INTO node_plans SELECT id,100+(server_id-10000)%25 FROM nodes WHERE id BETWEEN 20000 AND 21499; ANALYZE;")
 start();asyncio.run(workload())
 expected_up=sum(counters)*10*101;expected_down=sum(counters)*10*203
 actual=sql('SELECT sum(upload)||\',\'||sum(download) FROM grants WHERE id BETWEEN 30000 AND 39999');assert actual==f'{expected_up},{expected_down}',actual
 assert sql('SELECT sum(billed_upload)||\',\'||sum(billed_download) FROM daily_usage WHERE user_id BETWEEN 30000 AND 39999')==actual
 assert sql('SELECT count(*) FROM usage_cursors')=='10000'
 report['exact_counters']=True;report['errors']=dict(errors);report['measurements']={k:measurement(k,v) for k,v in samples.items()}
 report['controller_memory']=[l for l in pathlib.Path(f'/proc/{process.pid}/status').read_text().splitlines() if l.startswith(('VmRSS:','VmHWM:','Threads:'))]
 report['database_deadlocks']=int(sql("SELECT deadlocks FROM pg_stat_database WHERE datname=current_database()"))
 report['artifact_directory']=str(root);out=pathlib.Path(os.environ.get('ASTRIVA_LOAD_REPORT',str(root/'fleet-report.json')));out.write_text(json.dumps(report,indent=2));print(json.dumps(report),flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
