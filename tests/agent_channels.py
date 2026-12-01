#!/usr/bin/env python3
"""Real PostgreSQL channel isolation, config push, admission and cumulative multiplier accounting."""
import pathlib,sys,hashlib,uuid,asyncio,time
import aiohttp
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
tokens=['a'*64,'b'*64]
class Lane:
 def __init__(self,ws):self.ws=ws;self.pending={};self.events=asyncio.Queue();self.id=0;self.reader=asyncio.create_task(self.read())
 async def read(self):
  async for message in self.ws:
   if message.type==aiohttp.WSMsgType.TEXT:
    v=message.json()
    if v.get('event'):await self.events.put(v)
    elif v['id'] in self.pending:self.pending.pop(v['id']).set_result(v)
 async def call(self,op,body,status=200):
  self.id+=1;future=asyncio.get_running_loop().create_future();self.pending[self.id]=future
  await self.ws.send_json({'id':self.id,'op':op,'body':body});v=await asyncio.wait_for(future,10)
  assert v['status']==status,v;return v['body']
 async def config(self,predicate=lambda b:True):
  until=asyncio.get_running_loop().time()+8
  while True:
   v=await asyncio.wait_for(self.events.get(),until-asyncio.get_running_loop().time())
   if v['status']==200 and predicate(v['body']):return v['body']
 async def close(self):await self.ws.close();await self.reader
async def run():
 async with aiohttp.ClientSession() as client:
  lanes=[]
  async def connect(kind,i=0):
   w=await client.ws_connect(origin+'/api/agent/channel/'+kind,headers={'Authorization':'Bearer '+tokens[i]},max_msg_size=8*1024*1024);lane=Lane(w);lanes.append(lane);return lane
  try:
   try:await client.ws_connect(origin+'/api/agent/channel/control',headers={'Authorization':'Bearer '+'c'*64});assert False
   except aiohttp.WSServerHandshakeError as e:assert e.status==401
   control=await connect('control');initial=await control.config();assert len(initial['nodes'])==1
   control2=await connect('control',1);await control2.config()
   telemetry=await connect('telemetry');admission=await connect('admission');telemetry2=await connect('telemetry',1)
   dev={'grant_id':200,'node_id':1000,'ip':'203.0.113.1'}
   assert (await admission.call('admit',dev))['allowed']
   await admission.call('heartbeat',{},400)
   await telemetry.call('admit',dev,400)
   passed('authenticated channels enforce operation separation; real device admission succeeds')
   queue=dict(pending_entries=11,durable_entries=7,sending_entries=3,oldest_unacked_seconds=9,write_in_progress=False,persistence_healthy=True,confirmed_batches=4,failed_batches=1,uptime_seconds=120)
   def hb(run,up,down=0,rate=12500,node=1000):return {'report_queue':queue,'version':'0.10.2','core_version':'fixture','revision':'','running':True,'error':'','usage':[{'run_id':run,'grant_id':200,'node_id':node,'multiplier_bps':rate,'upload':up,'download':down}]}
   run=str(uuid.uuid4())
   for up,down in [(1,3),(2,6),(2,6),(1,2),(7,11)]:assert (await telemetry.call('heartbeat',hb(run,up,down)))['ok']
   assert sql('SELECT upload||\',\'||download FROM grants WHERE id=200')=='8,13'
   assert sql('SELECT sum(upload)||\',\'||sum(download)||\',\'||sum(billed_upload)||\',\'||sum(billed_download) FROM daily_usage')=='7,11,8,13'
   await telemetry.call('heartbeat',hb(run,8,11,rate=10000),400)
   passed('fractional multiplier uses cumulative integer-floor deltas; duplicates, older values and batch multiplier tampering cannot overcharge')
   sql('UPDATE nodes SET multiplier_bps=0 WHERE id=1000');await control.config(lambda d:d['nodes'][0]['multiplier_bps']==0)
   free=str(uuid.uuid4());await telemetry.call('heartbeat',hb(free,1000,3000,rate=0))
   await telemetry.call('heartbeat',hb(run,11,19)) # delayed old-generation counters retain historical multiplier
   assert sql('SELECT upload||\',\'||download FROM grants WHERE id=200')=='13,23'
   assert sql('SELECT sum(upload)||\',\'||sum(download) FROM daily_usage')=='1011,3019'
   sql('UPDATE nodes SET multiplier_bps=10000 WHERE id=1000');await control.config(lambda d:d['nodes'][0]['multiplier_bps']==10000)
   new=str(uuid.uuid4());other=str(uuid.uuid4())
   await asyncio.gather(*(telemetry.call('heartbeat',hb(new,101,203,10000)) if i%2==0 else telemetry2.call('heartbeat',hb(other,101,203,25000,1001)) for i in range(2)))
   assert sql('SELECT upload||\',\'||download FROM grants WHERE id=200')=='366,733'
   passed('zero, one and 2.5x rates across two servers remain exact; changing a node rate preserves delayed accounting for old runs')
   # Lost acknowledgement: close after sending and retry exact cumulative values over a replacement connection.
   lost=str(uuid.uuid4());await telemetry.ws.send_json({'id':9999,'op':'heartbeat','body':hb(lost,17,23,10000)})
   await asyncio.sleep(.2);await telemetry.close();telemetry=await connect('telemetry')
   await telemetry.call('heartbeat',hb(lost,17,23,10000))
   assert sql('SELECT upload||\',\'||download FROM grants WHERE id=200')=='383,756'
   passed('disconnect/reconnect and lost acknowledgement preserve exactly-once cumulative charges')
   # Hold usage cursor writes; admission for the same valid user must not wait on metering work.
   lockenv={**env,'PGPASSWORD':urllib.parse.unquote(dsn.password)}
   lock=subprocess.Popen(['psql','-h',dsn.hostname,'-p',str(dsn.port or 5432),'-U',urllib.parse.unquote(dsn.username),'-d',dsn.path[1:],'-At'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,env=lockenv)
   lock.stdin.write("BEGIN; LOCK usage_cursors IN ACCESS EXCLUSIVE MODE; SELECT 'ready';\n");lock.stdin.flush()
   while lock.stdout.readline().strip()!='ready':pass
   pending=asyncio.create_task(telemetry.call('heartbeat',hb(new,102,204,10000)))
   await asyncio.sleep(.2);at=time.monotonic();assert (await admission.call('admit',dev))['allowed'];elapsed=time.monotonic()-at;assert elapsed<1,elapsed
   monitoring=admin.call('/admin/communications')[0]
   assert monitoring['controller']['lanes'][0]['active']>=1,'in-flight database wait not observable'
   assert monitoring['connections'][0]>=2 and monitoring['connections'][1]>=1 and monitoring['connections'][2]>=2
   assert monitoring['agents']['pending']==22 and monitoring['agents']['durable']==14
   assert len(monitoring['controller']['minutes'])==60
   passed('dashboard reflects real WSS connections, processing gauge and last reported agent queues during a DB wait')
   lock.stdin.write('ROLLBACK;\n\\q\n');lock.stdin.flush();lock.wait(timeout=5);await pending
   passed(f'blocked metering transaction leaves the independent authorization channel responsive ({elapsed:.3f}s)')
   sql('UPDATE grants SET quota_bytes=upload+download WHERE id=200')
   await control.config(lambda d:not d['nodes'][0]['users'])
   assert not (await admission.call('admit',dev))['allowed']
   assert (await telemetry.call('devices',{'devices':[dev]}))['denied']
   sql("UPDATE grants SET quota_bytes=1000000,expires_at=now()-interval '1 second' WHERE id=200")
   assert not (await admission.call('admit',dev))['allowed']
   sql("UPDATE grants SET expires_at=now()+interval '1 day' WHERE id=200")
   await control.config(lambda d:len(d['nodes'][0]['users'])==1)
   assert (await admission.call('admit',dev))['allowed']
   passed('quota exhaustion pushes revocation and rejects new/existing leases; expiry denies, renewed authorization resumes only after validation')
   for rate in [3333,1000000]:
    sql(f'UPDATE nodes SET multiplier_bps={rate} WHERE id=1000');await control.config(lambda d:d['nodes'][0]['multiplier_bps']==rate)
    before=tuple(map(int,sql("SELECT upload||','||download FROM grants WHERE id=200").split(',')));fraction=str(uuid.uuid4())
    for up,down in [(1,3),(2,6),(7,11)]:await telemetry.call('heartbeat',hb(fraction,up,down,rate))
    after=tuple(map(int,sql("SELECT upload||','||download FROM grants WHERE id=200").split(',')))
    assert after==(before[0]+7*rate//10000,before[1]+11*rate//10000),(rate,before,after)
   passed('0.3333x and maximum 100x split increments produce the exact cumulative rounded charge')
   for _ in range(55):await admission.call('heartbeat',{'secret':'never-log-this-value'},400)
   monitoring=admin.call('/admin/communications')[0]
   assert len(monitoring['controller']['errors'])==50
   assert 'never-log-this-value' not in json.dumps(monitoring)
   assert monitoring['controller']['lanes'][1]['totals']['rejected']>=56
   sql("UPDATE servers SET last_seen=now()-interval '2 minutes' WHERE id=101")
   monitoring=admin.call('/admin/communications')[0]
   assert monitoring['agents']['stale']==1 and monitoring['agents']['pending']==11
   legacy=dict(version='legacy',core_version='fixture',revision='',running=True,error='',usage=[])
   admin.call('/agent/heartbeat','POST',legacy,headers={'Authorization':'Bearer '+tokens[0]})
   monitoring=admin.call('/admin/communications')[0]
   assert monitoring['agents']['unsupported']==1 and monitoring['agents']['pending']==0
   assert any(e['transport']=='wss' for e in monitoring['controller']['errors'])
   passed('bounded recent errors omit request payloads; stale and legacy-agent queues are excluded instead of shown as current')
   sql('UPDATE servers SET enabled=false WHERE id=100')
   await admission.call('admit',dev,401);await telemetry.call('heartbeat',hb(new,103,205,10000),401)
   passed('server revocation invalidates already-established authenticated channels')
  finally:
   for lane in lanes:await lane.close()
try:
 sql("INSERT INTO users(id,email,name,password_hash) VALUES(2,'channel@example.test','fixture',(SELECT password_hash FROM users WHERE id=1)); INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit) VALUES(100,'fixture',30,1000000,3); INSERT INTO grants(id,user_id,plan_id,quota_bytes,expires_at) VALUES(200,2,100,1000000,now()+interval '1 day');")
 # The credential must be encrypted by the application's existing provisioning path.
 start();admin=Client();admin.login(email,secret)
 Client().call('/admin/communications',status=401)
 regular=Client();regular.login('channel@example.test',secret);regular.call('/admin/communications',status=403)
 passed('communications diagnostics require administrator authorization')
 # Any subscription view ensures the credential exists without exposing a real user's data.
 # Fixtures use direct AES-GCM with the same documented database envelope.
 from cryptography.hazmat.primitives.ciphers.aead import AESGCM
 def seal(v):
  nonce=os.urandom(12);return 'v1:'+nonce.hex()+':'+AESGCM(bytes.fromhex(env['ASTRIVA_DATA_KEY'])).encrypt(nonce,v.encode(),None).hex()
 tok='d'*64;sql(f"INSERT INTO proxy_credentials(user_id,password,token,token_hash) VALUES(2,'{seal(str(uuid.uuid4()))}','{seal(tok)}',decode('{hashlib.sha256(tok.encode()).hexdigest()}','hex'))")
 for i,t in enumerate(tokens):sql(f"INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES({100+i},'server','192.0.2.{i+1}',22,'fixture',decode('{hashlib.sha256(t.encode()).hexdigest()}','hex')); INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain,multiplier_bps) VALUES({1000+i},{100+i},'node','node.example.test',20443,'node.example.test','acme','node.example.test',{12500 if i==0 else 25000}); INSERT INTO node_plans VALUES({1000+i},100);")
 asyncio.run(run());print('Channel regression checks:',len(checks),'Artifacts:',root,flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
