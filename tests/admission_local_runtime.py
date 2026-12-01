#!/usr/bin/env python3
"""Real agent + AnyTLS/SS cores. Controller faults are isolated synthetic WSS.
Usage: admission_local_runtime.py AGENT CORE; same TLS env as agent_wss_runtime.
"""
import asyncio,base64,json,os,pathlib,socket,ssl,subprocess,sys,tempfile,time,uuid
from aiohttp import web,ClientSession,UnixConnector,TCPConnector
os.umask(0o077)
root=pathlib.Path(tempfile.mkdtemp(prefix='astriva-admission-local-'))
agent,core=map(lambda p:str(pathlib.Path(p).resolve()),sys.argv[1:3]);host=os.environ['ASTRIVA_TEST_SMTP_NAME'];assert socket.gethostbyname(host)=='127.0.0.1'
# The production core correctly rejects private destinations. Use an explicitly
# supplied, locally assigned public address; never relax that audit boundary.
echo_ip=os.environ['ASTRIVA_TEST_ECHO_IP']
with socket.socket() as s:s.bind((echo_ip,0))
token='a'*64;password=str(uuid.uuid4());processes=[];checks=[]
def port():
 with socket.socket() as s:s.bind(('127.0.0.1',0));return s.getsockname()[1]
cert=pathlib.Path(os.environ['ASTRIVA_TEST_SMTP_CERT']).read_text();key=pathlib.Path(os.environ['ASTRIVA_TEST_SMTP_KEY']).read_text()
users=[dict(grant_id=1,user_id=1,password=password,expires_at=int(time.time())+3600)]
nodes=[dict(id=1,name='fixture',protocol='anytls',port=port(),server_name=host,cert_mode='uploaded',cert_domain=host,acme_email='',certificate=cert,private_key=key,padding=[],users=users,rules=[],multiplier_bps=10000)]
serverkey=base64.b64encode(os.urandom(16)).decode();sspassword=base64.b64encode(os.urandom(16)).decode()
nodes.append(dict(id=2,name='SS fixture',protocol='shadowsocks',port=port(),server_name='',cert_mode='none',cert_domain='',acme_email='',certificate='',private_key='',padding=[],users=[dict(grant_id=1,user_id=1,password=sspassword,expires_at=int(time.time())+3600)],rules=[],multiplier_bps=25000,ss_method='2022-blake3-aes-128-gcm',ss_server_key=serverkey,ss_obfs='none',ss_host=''))
state=dict(channels={},allow=True,delay=.03,calls=0,epoch=1,revision='first',ttl=1000,omit_ttl=False,omit_epoch=False,report_denied=[],hold=False,hold_ready=None,release=None,heartbeat=[],last_device=None,hold_devices=False,device_ready=None,device_release=None)
def config():
 v=dict(id=0,event='config',status=200,authorization_epoch=str(state['epoch']),body=dict(revision=state['revision'],lease_seconds=60,nodes=nodes))
 if state['omit_epoch']:v.pop('authorization_epoch')
 return v
def passed(message):checks.append(message);print('PASS',message,flush=True)
async def wait(fn,seconds=15):
 until=time.monotonic()+seconds
 while time.monotonic()<until:
  if fn():return
  await asyncio.sleep(.02)
 raise AssertionError('agent wait timed out')
async def main():
 tasks=set();ws_seen={};deny_received=asyncio.Event()
 async def handle(request):
  assert request.headers.get('Authorization')=='Bearer '+token
  lane=request.match_info['lane'];ws=web.WebSocketResponse(heartbeat=10);await ws.prepare(request);state['channels'][lane]=ws;ws_seen[lane]=ws_seen.get(lane,0)+1
  if lane=='control':await ws.send_json(config())
  async def reply(v):
   op=v['op'];status=200
   if op=='admit':
    state['calls']+=1;allow=state['allow'];ttl=state['ttl']
    if state['hold']:state['hold_ready'].set();await state['release'].wait()
    await asyncio.sleep(state['delay']);body={'allowed':allow}
    if not state['omit_ttl']:body['cache_ttl_ms']=ttl if allow else 0
   elif op=='devices':
    if state['hold_devices']:state['device_ready'].set();await state['device_release'].wait()
    state['last_device']=v['body'];body={'denied':state['report_denied']}
    if state['report_denied']:deny_received.set()
   elif op=='heartbeat':state['heartbeat'].append(v['body']);body={'ok':True}
   else:status=400;body={}
   if not ws.closed:await ws.send_json(dict(id=v['id'],status=status,body=body))
  try:
   async for m in ws:
    if m.type==web.WSMsgType.TEXT:
     job=asyncio.create_task(reply(m.json()));tasks.add(job);job.add_done_callback(tasks.discard)
  finally:
   if state['channels'].get(lane) is ws:state['channels'].pop(lane,None)
  return ws
 async def nofallback(request):return web.json_response({'error':'fallback deliberately unavailable'},status=503)
 async def echo(request):
  if request.remote not in [echo_ip,'127.0.0.1','::1']:return web.Response(status=403)
  return web.Response(body=b'local-admission-ok'+b'x'*8192)
 app=web.Application();app.router.add_get('/api/agent/channel/{lane}',handle);app.router.add_route('*','/api/agent/{rest}',nofallback)
 runner=web.AppRunner(app);await runner.setup();ctx=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);ctx.load_cert_chain(os.environ['ASTRIVA_TEST_SMTP_CERT'],os.environ['ASTRIVA_TEST_SMTP_KEY']);listen=port();await web.TCPSite(runner,'127.0.0.1',listen,ssl_context=ctx).start()
 eapp=web.Application();eapp.router.add_get('/',echo);erunner=web.AppRunner(eapp);await erunner.setup();echoport=port();await web.TCPSite(erunner,echo_ip,echoport).start()
 data=root/'data';data.mkdir();cfg=root/'agent.json';cfg.write_text(json.dumps(dict(controller=f'https://{host}:{listen}',token=token,core_path=core,data_dir=str(data),stats_port=19091)))
 log=(root/'agent.log').open('w');p=subprocess.Popen([agent,'--config',str(cfg)],env={**os.environ,'NO_PROXY':host,'no_proxy':host},stdout=log,stderr=log);processes.append((p,log))
 async def refresh():
  while True:
   await asyncio.sleep(10)
   if 'control' in state['channels']:await state['channels']['control'].send_json(config())
 refresher=asyncio.create_task(refresh())
 async def fence():
  state['epoch']+=1;await state['channels']['control'].send_json(config());await asyncio.sleep(.08)
 try:
  await wait(lambda:len(state['channels'])==3 and (data/'admission.sock').exists());await asyncio.sleep(.4)
  async with ClientSession(connector=UnixConnector(path=str(data/'admission.sock'),limit=0)) as local:
   async def admit(ip='203.0.113.1',node=1,grant=1):
    async with local.post('http://localhost/admit',headers={'Authorization':'Bearer '+token},json=dict(grant_id=grant,node_id=node,ip=ip)) as r:return r.status,await r.json()
   async def batch(n=100):return await asyncio.gather(*(admit() for _ in range(n)))
   for parallel in [20,100,500]:
    await fence();before=state['calls'];at=time.monotonic();values=await batch(parallel)
    assert all(status==200 and b['allowed'] for status,b in values),values[:3]
    assert state['calls']-before==1,(parallel,state['calls']-before)
    passed(f'{parallel} concurrent socket requests share one actual WSS admission ({time.monotonic()-at:.3f}s)')
   before=state['calls'];assert (await admit())[1]['allowed'];assert (await admit(ip='::ffff:203.0.113.1'))[1]['allowed'];assert state['calls']==before
   await asyncio.sleep(1.05);assert (await admit())[1]['allowed'];assert state['calls']==before+1
   passed('same normalized IPv4/IPv6-mapped IP reuses the local result; hits do not extend the one-second lease')
   before=state['calls'];await admit(ip='203.0.113.2');await admit(node=2);await admit(grant=2);assert state['calls']==before+3
   passed('different IP, node and grant never share a cached authorization')
   await fence();state['allow']=False;before=state['calls'];v=await batch();assert all(status==200 and b['allowed'] is False for status,b in v);assert state['calls']==before+1
   await admit();assert state['calls']==before+2;state['allow']=True;await fence()
   passed('explicit rejection is shared but never cached after completion')
   for field in ['omit_ttl','omit_epoch']:
    state[field]=True;await fence();before=state['calls'];await admit();await admit();assert state['calls']==before+2,(field,state['calls']-before);state[field]=False;await fence()
   passed('old controller responses/configuration safely disable result caching')
   state['ttl']=100;await fence();await admit();before=state['calls'];await asyncio.sleep(.12);await admit();assert state['calls']==before+1;state['ttl']=1000
   passed('shorter controller TTL bounds grant expiry instead of using a fixed local lifetime')
   await fence();state['hold']=True;state['hold_ready']=asyncio.Event();state['release']=asyncio.Event();job=asyncio.create_task(batch())
   await asyncio.wait_for(state['hold_ready'].wait(),3);state['allow']=False;await fence();state['release'].set();v=await job;assert not any(status==200 and b.get('allowed') for status,b in v)
   state['hold']=False;await asyncio.sleep(.08);assert not (await admit())[1]['allowed'];state['allow']=True;await fence()
   passed('policy epoch change with the SAME config hash fences delayed in-flight allows and every follower')
   # Cancelling the first waiter cannot cancel the work shared by another one.
   state['delay']=.2;await fence();before=state['calls'];leader=asyncio.create_task(admit());await wait(lambda:state['calls']>before);follower=asyncio.create_task(admit());await asyncio.sleep(.02);leader.cancel();await asyncio.gather(leader,return_exceptions=True)
   assert (await follower)[1]['allowed'];assert state['calls']==before+1;state['delay']=.03
   passed('cancelled leader does not cancel the surviving follower or strand its admission')
   await fence();state['delay']=2.1;at=time.monotonic();v=await batch()
   assert not any(status==200 and b.get('allowed') for status,b in v);assert time.monotonic()-at<2.3
   state['allow']=False;state['delay']=.03;await asyncio.sleep(.3);assert not (await admit())[1]['allowed'];state['allow']=True
   passed('shared request timeout stays bounded and a late successful response cannot populate the cache')
   for lane in ['admission','control']:
    await fence();await admit();old=state['channels'][lane];await old.close();await asyncio.sleep(.08);state['allow']=False
    v=await admit();assert not (v[0]==200 and v[1].get('allowed')),lane
    await wait(lambda:lane in state['channels'] and state['channels'][lane] is not old);state['allow']=True;await fence();assert (await admit())[1]['allowed']
   passed('both admission/control disconnect clear cached results; unavailable fallback fails closed and reconnect recovers')
   # AnyTLS multiplex streams and SS TCP connections through their actual cores.
   for n in nodes:
    clientport=port();out=dict(type=n['protocol'],server='127.0.0.1',server_port=n['port'],password=password)
    if n['protocol']=='anytls':out['tls']=dict(enabled=True,server_name=host)
    else:out.update(method=n['ss_method'],password=serverkey+':'+sspassword)
    configpath=root/f'client-{n["id"]}.json';configpath.write_text(json.dumps(dict(log=dict(level='warn'),inbounds=[dict(type='mixed',listen='127.0.0.1',listen_port=clientport)],outbounds=[out])))
    flog=(root/f'client-{n["id"]}.log').open('w');client=subprocess.Popen([core,'run','-c',str(configpath)],stdout=flog,stderr=flog);processes.append((client,flog));await asyncio.sleep(.4);assert client.poll() is None
    await fence();before=state['calls']
    async with ClientSession(connector=TCPConnector(limit=0,force_close=True)) as http:
     async def get():
      async with http.get(f'http://{echo_ip}:{echoport}/',proxy=f'http://127.0.0.1:{clientport}',timeout=aiohttp_timeout()) as r:assert r.status==200 and await r.read()==b'local-admission-ok'+b'x'*8192
     await asyncio.gather(*(get() for _ in range(100)))
    calls=state['calls']-before;assert 1<=calls<=3,(n['protocol'],calls)
    passed(f'real {n["protocol"]}: 100 proxy transfers pass using {calls} controller admissions')
    client.terminate();await asyncio.to_thread(client.wait,10)
   state['hold_devices']=True;state['device_ready']=asyncio.Event();state['device_release']=asyncio.Event();await asyncio.wait_for(state['device_ready'].wait(),5)
   await fence();await admit();state['report_denied']=[dict(grant_id=1,ip='203.0.113.1')];state['allow']=False;state['device_release'].set();state['hold_devices']=False;await asyncio.wait_for(deny_received.wait(),1);await asyncio.sleep(.03)
   assert not (await admit())[1]['allowed'];state['report_denied']=[];state['allow']=True
   passed('periodic device revocation invalidates local cached permission')
   assert token not in (root/'agent.log').read_text()
   (root/'results.json').write_text(json.dumps(checks,indent=2));print('Artifacts:',root,flush=True)
 finally:
  refresher.cancel();await asyncio.gather(refresher,return_exceptions=True)
  for process,handle in reversed(processes):
   if process.poll() is None:process.terminate();await asyncio.to_thread(process.wait,15)
   handle.close()
  for ws in list(state['channels'].values()):await ws.close()
  for task in tasks:task.cancel()
  await asyncio.gather(*tasks,return_exceptions=True);await runner.cleanup();await erunner.cleanup()
def aiohttp_timeout():
 from aiohttp import ClientTimeout
 return ClientTimeout(total=10)
asyncio.run(main())
