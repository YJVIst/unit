#!/usr/bin/env python3
"""1,000 servers, 1,500 nodes; ASTRIVA_USERS_PER_NODE=100 models 150,000 online users. Requires aiohttp/cryptography.
Guarded *_test PostgreSQL fixture only; no real nodes, emails or external traffic.
Three real WSS lanes per server through an isolated TLS reverse proxy.
"""
import pathlib,sys,hashlib,uuid,asyncio,time,statistics,collections
import aiohttp
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
FLEET=int(os.environ.get('ASTRIVA_LOAD_SERVERS','1000'));assert 2<=FLEET<=1000
HALF=FLEET//2;NODES=FLEET+HALF;DURATION=int(os.environ.get('ASTRIVA_LOAD_SECONDS','60'))
PER_NODE=int(os.environ.get('ASTRIVA_USERS_PER_NODE','0'));assert 0<=PER_NODE<=1000
COUNTS=[PER_NODE*(2 if i<HALF else 1) if PER_NODE else 10 for i in range(FLEET)]
OFFSETS=[];USERS=0
for count in COUNTS:OFFSETS.append(USERS);USERS+=count
PLANS=FLEET if PER_NODE else min(25,FLEET)
report={'servers':FLEET,'nodes':NODES,'active_users':USERS,'minimum_online_per_node':PER_NODE or 5,'tick_seconds':3,'paced_seconds':DURATION,'cpu_count':os.cpu_count(),'controller_cpuset':env.get('ASTRIVA_TEST_CPUSET','host default'),'measurements':{},'errors':{},'pool_settings':{k:env.get(k,'default') for k in ['ASTRIVA_DB_CONNECTIONS','ASTRIVA_AGENT_DB_CONNECTIONS','ASTRIVA_ADMISSION_DB_CONNECTIONS','ASTRIVA_CONTROL_DB_CONNECTIONS']}}
tokens=[uuid.uuid4().hex+uuid.uuid4().hex for _ in range(FLEET)];runs=[str(uuid.uuid4()) for _ in tokens];revisions=['']*FLEET;counters=[0]*FLEET;samples=collections.defaultdict(list);errors=collections.Counter()
def seal(value):
 nonce=os.urandom(12);return 'v1:'+nonce.hex()+':'+AESGCM(bytes.fromhex(env['ASTRIVA_DATA_KEY'])).encrypt(nonce,value.encode(),None).hex()
def measurement(name,values):
 values=sorted(values);return {'requests':len(values),'p50_ms':round(statistics.median(values)*1000,2),'p95_ms':round(values[int((len(values)-1)*.95)]*1000,2),'p99_ms':round(values[int((len(values)-1)*.99)]*1000,2),'max_ms':round(max(values)*1000,2)} if values else {}
RATES=[0,3333,10000,12500,25000,1000000]
def node_for(i,j):return 20000+FLEET+i if i<HALF and j>=COUNTS[i]//2 else 20000+i
def rate_for(node):return RATES[(node-20000)%len(RATES)]
def body(i,k):
 return {'version':'0.8.0','core_version':'fixture','revision':revisions[i],'running':True,'error':'','usage':[{'run_id':runs[i],'grant_id':30000+OFFSETS[i]+j,'node_id':node_for(i,j),'multiplier_bps':rate_for(node_for(i,j)),'upload':k*101,'download':k*203} for j in range(COUNTS[i])]}
def devices(i):return {'devices':[{'grant_id':30000+OFFSETS[i]+j,'node_id':node_for(i,j),'ip':f'203.0.{i//250}.{i%250+1}'} for j in range(COUNTS[i])]}
async def workload():
 from agent_channels_client import Lane
 from tls_proxy import proxy
 with proxy(root,origin) as (secure,ssl_context):
  connector=aiohttp.TCPConnector(limit=0,ssl=ssl_context)
  async with aiohttp.ClientSession(connector=connector) as client:
   lanes={};sem=asyncio.Semaphore(32);initial=[]
   async def warm(i):
    async with sem:
     at=time.perf_counter();headers={'Authorization':'Bearer '+tokens[i]}
     for name in ['control','telemetry','admission']:
      w=await client.ws_connect(secure+'/api/agent/channel/'+name,headers=headers,max_msg_size=8*1024*1024,timeout=aiohttp.ClientWSTimeout(ws_close=2))
      lanes[i,name]=Lane(w)
     value=await asyncio.wait_for(lanes[i,'control'].events.get(),30)
     assert value['status']==200,value;revisions[i]=value['body']['revision']
     samples['initial_config'].append(time.perf_counter()-at)
   at=time.perf_counter();await asyncio.gather(*(warm(i) for i in range(FLEET)));report['initial_config_seconds']=round(time.perf_counter()-at,3)
   print('TLS channels established',len(lanes),'in',report['initial_config_seconds'],flush=True)
   async def call(i,path,data,strict=True,timeout=8,label=None):
    at=time.perf_counter()
    try:
     lane='admission' if path=='admit' else 'telemetry'
     value=await asyncio.wait_for(lanes[i,lane].call(path,data),timeout)
     if value['status']!=200:raise RuntimeError('status '+str(value['status'])+': '+str(value.get('body',{}).get('error',''))[:80])
     value=value['body']
     if path=='devices' and value.get('denied'):raise RuntimeError('unexpected device denial')
     if path=='admit' and value.get('allowed') is not True:raise RuntimeError('unexpected admission denial')
     if path=='heartbeat' and value.get('ok') is not True:raise RuntimeError('missing accounting acknowledgement')
    except Exception as e:
     errors[path+':'+(str(e) if isinstance(e,RuntimeError) else type(e).__name__)]+=1
     if strict:raise
    finally:samples[label or path].append(time.perf_counter()-at)
   if PER_NODE:
    # Start the measured workload with already-online users, not 150,000 sequential
    # cold logins whose early device leases would expire before the fixture is ready.
    maps=','.join(f"({10000+i},{30000+OFFSETS[i]},{30000+OFFSETS[i]+COUNTS[i]-1},{30000+OFFSETS[i]+COUNTS[i]//2},{20000+i},{20000+FLEET+i if i<HALF else 20000+i},'203.0.{i//250}.{i%250+1}')" for i in range(FLEET))
    await asyncio.to_thread(sql,"WITH mapping(server,first_user,last_user,split_user,node1,node2,ip) AS(VALUES "+maps+") INSERT INTO online_devices(server_id,user_id,ip,admitted,last_seen) SELECT m.server,g.user_id,m.ip::inet,true,clock_timestamp() FROM mapping m JOIN grants g ON g.user_id BETWEEN m.first_user AND m.last_user")
    await asyncio.to_thread(sql,"WITH mapping(server,first_user,last_user,split_user,node1,node2,ip) AS(VALUES "+maps+") INSERT INTO node_online(node_id,user_id,last_seen) SELECT CASE WHEN g.user_id>=m.split_user THEN m.node2 ELSE m.node1 END,g.user_id,clock_timestamp() FROM mapping m JOIN grants g ON g.user_id BETWEEN m.first_user AND m.last_user")
    await asyncio.to_thread(sql,'UPDATE online_devices SET last_seen=clock_timestamp(); UPDATE node_online SET last_seen=clock_timestamp(); ANALYZE online_devices; ANALYZE node_online; ANALYZE usage_cursors;')
    report['initial_devices']='pre-admitted online fixture'
   else:
    async def seed(i):
     async with sem:await call(i,'devices',devices(i),timeout=30,label='initial_devices')
    at=time.perf_counter();await asyncio.gather(*(seed(i) for i in range(FLEET)));report['initial_devices_seconds']=round(time.perf_counter()-at,3)
   print('initial devices ready',USERS,flush=True)
   cpu_before=sum(map(int,pathlib.Path(f'/proc/{process.pid}/stat').read_text().split()[13:15]))
   start_at=time.monotonic();cycles=[]
   async def actor(i):
    due=start_at+3*i/FLEET
    while due<start_at+DURATION:
     await asyncio.sleep(max(0,due-time.monotonic()));at=time.perf_counter();counters[i]+=1
     await asyncio.gather(call(i,'devices',devices(i),strict=False),call(i,'heartbeat',body(i,counters[i]),strict=False),call(i,'admit',devices(i)['devices'][counters[i]%COUNTS[i]],strict=False,timeout=1.9))
     cycles.append(time.perf_counter()-at);due+=3
     if due<time.monotonic():due+=3*int((time.monotonic()-due)//3)
   await asyncio.gather(*(actor(i) for i in range(FLEET)))
   cpu_after=sum(map(int,pathlib.Path(f'/proc/{process.pid}/stat').read_text().split()[13:15]));report['controller_cpu_seconds']=round((cpu_after-cpu_before)/os.sysconf('SC_CLK_TCK'),3)
   report['tls_connections']=len(lanes);report['paced_actual_seconds']=round(time.monotonic()-start_at,3);report['completed_cycles']=len(cycles);report['cycle']=measurement('cycle',cycles);report['minimum_cycles_per_server']=min(counters);report['expected_cycles_per_server']=DURATION//3
   # Retain overloaded-phase failures, but let already-running transactions drain
   # before verifying durable cumulative recovery with a smaller retry window.
   drain=asyncio.Semaphore(4)
   async def flush(i):
    async with drain:
     for attempt in range(6):
      try:
       await call(i,'heartbeat',body(i,counters[i]),timeout=30,label='flush')
       await call(i,'heartbeat',body(i,max(0,counters[i]-1)),timeout=30,label='flush_old')
       return
      except Exception:
       if attempt==5:raise
       await asyncio.sleep(min(8,1+attempt*2))
   await asyncio.gather(*(flush(i) for i in range(FLEET)))
   report['control_pushes']=sum(l.events.qsize() for (i,name),l in lanes.items() if name=='control')
   await asyncio.gather(*(l.close() for l in lanes.values()))

try:
 values=','.join(f"({10000+i},'load-server-{i}','198.18.{i//250}.{i%250+1}',22,'fixture',decode('{hashlib.sha256(t.encode()).hexdigest()}','hex'))" for i,t in enumerate(tokens));sql('INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES'+values)
 sql(f"INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit) SELECT 100+i,'load-plan-'||i,30,1099511627776,3 FROM generate_series(0,{PLANS-1})i; INSERT INTO users(id,email,name,password_hash) SELECT 30000+i,'load'||i||'@example.test','load-user-'||i,(SELECT password_hash FROM users WHERE id=1) FROM generate_series(0,{USERS-1})i;")
 maps=','.join(f"({30000+OFFSETS[i]},{30000+OFFSETS[i]+COUNTS[i]-1},{100+i%PLANS})" for i in range(FLEET))
 sql("WITH mapping(first_user,last_user,plan) AS(VALUES "+maps+") INSERT INTO grants(id,user_id,plan_id,quota_bytes,expires_at) SELECT u.id,u.id,m.plan,1099511627776,now()+interval '30 days' FROM mapping m JOIN users u ON u.id BETWEEN m.first_user AND m.last_user")
 values=[]
 for i in range(USERS):
  t=uuid.uuid4().hex+uuid.uuid4().hex;values.append(f"({30000+i},'{seal(str(uuid.uuid4()))}','{seal(t)}',decode('{hashlib.sha256(t.encode()).hexdigest()}','hex'))")
  if len(values)>=2000 or i==USERS-1:
   sql('INSERT INTO proxy_credentials(user_id,password,token,token_hash) VALUES'+','.join(values));values=[]
 sql(f"INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain,acme_email) SELECT 20000+i,10000+i%{FLEET},'load-node-'||i,'node.example.test',20443+i/{FLEET},'node.example.test','acme','node.example.test','acme@example.test' FROM generate_series(0,{NODES-1})i; UPDATE nodes SET multiplier_bps=(ARRAY[0,3333,10000,12500,25000,1000000])[1+(id-20000)%6] WHERE id BETWEEN 20000 AND {20000+NODES-1}; INSERT INTO node_plans SELECT id,100+(server_id-10000)%{PLANS} FROM nodes WHERE id BETWEEN 20000 AND {20000+NODES-1}; ANALYZE;")
 start();asyncio.run(workload())
 expected_up=sum(counters[i]*101*rate_for(node_for(i,j))//10000 for i in range(FLEET) for j in range(COUNTS[i]));expected_down=sum(counters[i]*203*rate_for(node_for(i,j))//10000 for i in range(FLEET) for j in range(COUNTS[i]))
 actual=sql(f'SELECT sum(upload)||\',\'||sum(download) FROM grants WHERE id BETWEEN 30000 AND {30000+USERS-1}');assert actual==f'{expected_up},{expected_down}',actual
 assert sql(f'SELECT sum(billed_upload)||\',\'||sum(billed_download) FROM daily_usage WHERE user_id BETWEEN 30000 AND {30000+USERS-1}')==actual
 assert sql('SELECT count(*) FROM usage_cursors')==str(USERS)
 assert sql('SELECT count(DISTINCT node_id) FROM daily_usage')==str(NODES)
 assert sql("SELECT sum(upload)||','||sum(download) FROM daily_usage")==f'{sum(counters[i]*COUNTS[i] for i in range(FLEET))*101},{sum(counters[i]*COUNTS[i] for i in range(FLEET))*203}'
 report['mixed_multipliers']=RATES
 report['exact_counters']=True;report['errors']=dict(errors);report['measurements']={k:measurement(k,v) for k,v in samples.items()}
 report['controller_memory']=[l for l in pathlib.Path(f'/proc/{process.pid}/status').read_text().splitlines() if l.startswith(('VmRSS:','VmHWM:','Threads:'))]
 report['database_deadlocks']=int(sql("SELECT deadlocks FROM pg_stat_database WHERE datname=current_database()"))
 a=Client();a.login(email,secret);report['communications']=a.call('/admin/communications')[0]['controller']
 report['artifact_directory']=str(root);out=pathlib.Path(os.environ.get('ASTRIVA_LOAD_REPORT',str(root/'fleet-report.json')));out.write_text(json.dumps(report,indent=2));print(json.dumps(report),flush=True)
 if not os.environ.get('ASTRIVA_LOAD_ALLOW_ERRORS'):
  assert not errors,dict(errors)
  assert min(counters)==DURATION//3,report['minimum_cycles_per_server']
finally:
 report['errors']=dict(errors);report['measurements']={k:measurement(k,v) for k,v in samples.items()}
 report['artifact_directory']=str(root)
 out=pathlib.Path(os.environ.get('ASTRIVA_LOAD_REPORT',str(root/'fleet-report.json')));out.write_text(json.dumps(report,indent=2))
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
