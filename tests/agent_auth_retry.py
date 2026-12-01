#!/usr/bin/env python3
"""Loopback trusted-TLS integration: revoked credential backoff, durable usage,
reauthenticated recovery, immediate core stop and no secret logging."""
import asyncio,base64,json,os,pathlib,socket,ssl,subprocess,sys,tempfile,time,uuid
from aiohttp import web
os.umask(0o077);root=pathlib.Path(tempfile.mkdtemp(prefix='astriva-auth-retry-'));host=os.environ['ASTRIVA_TEST_SMTP_NAME'];assert socket.gethostbyname(host)=='127.0.0.1'
agent,core=map(lambda p:str(pathlib.Path(p).resolve()),sys.argv[1:3]);token='e'*64
state={'denied':True,'requests':0,'channels':{},'acks':0}
def port():
 with socket.socket() as s:s.bind(('127.0.0.1',0));return s.getsockname()[1]
def listening(p):
 try:
  with socket.create_connection(('127.0.0.1',p),timeout=.1):return True
 except OSError:return False
node=dict(id=1,name='fixture',protocol='shadowsocks',port=port(),ss_method='2022-blake3-aes-128-gcm',ss_server_key=base64.b64encode(os.urandom(16)).decode(),ss_obfs='none',ss_host='',multiplier_bps=10000,server_name='',cert_mode='none',cert_domain='',acme_email='',certificate='',private_key='',padding=[],users=[],rules=[])
def configuration():return {'revision':'fixture','lease_seconds':60,'nodes':[node]}
async def wait(fn,seconds=15):
 until=time.monotonic()+seconds
 while time.monotonic()<until:
  if fn():return
  await asyncio.sleep(.05)
 raise AssertionError('agent wait timed out')
async def main():
 async def handler(request):
  assert request.headers.get('Authorization')=='Bearer '+token;state['requests']+=1
  if state['denied']:return web.json_response({'error':'Unauthorized'},status=401)
  if '/channel/' in request.path:
   lane=request.match_info['lane'];ws=web.WebSocketResponse(heartbeat=10);await ws.prepare(request);state['channels'][lane]=ws
   if lane=='control':await ws.send_json({'id':0,'event':'config','status':200,'body':configuration(),'authorization_epoch':'1'})
   async for m in ws:
    if m.type!=web.WSMsgType.TEXT:continue
    v=m.json();state['requests']+=1;status=401 if state['denied'] else 200
    if v['op']=='heartbeat' and status==200:state['acks']+=1
    body={'ok':True} if v['op']=='heartbeat' else {'denied':[]} if v['op']=='devices' else {'allowed':True,'cache_ttl_ms':1000}
    await ws.send_json({'id':v['id'],'status':status,'body':body})
   return ws
  if request.path.endswith('/config'):return web.json_response(configuration())
  state['acks']+=1;return web.json_response({'ok':True})
 app=web.Application();app.router.add_get('/api/agent/channel/{lane}',handler);app.router.add_route('*','/api/agent/{path}',handler);runner=web.AppRunner(app);await runner.setup();ctx=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);ctx.load_cert_chain(os.environ['ASTRIVA_TEST_SMTP_CERT'],os.environ['ASTRIVA_TEST_SMTP_KEY']);listen=port();await web.TCPSite(runner,'127.0.0.1',listen,ssl_context=ctx).start()
 data=root/'data';data.mkdir();pending=[dict(run_id=str(uuid.uuid4()),grant_id=1,node_id=1,multiplier_bps=10000,upload=4096,download=8192)];(data/'usage.json').write_text(json.dumps(pending));cfg=root/'config.json';cfg.write_text(json.dumps({'controller':f'https://{host}:{listen}','token':token,'core_path':core,'data_dir':str(data),'stats_port':19091}));log=(root/'agent.log').open('w');p=subprocess.Popen([agent,'--config',str(cfg)],env={**os.environ,'NO_PROXY':host,'no_proxy':host},stdout=log,stderr=log)
 async def refresh():
  while True:
   await asyncio.sleep(3)
   w=state['channels'].get('control')
   if w is not None and not w.closed and not state['denied']:await w.send_json({'id':0,'event':'config','status':200,'body':configuration(),'authorization_epoch':'1'})
 task=asyncio.create_task(refresh())
 try:
  await wait(lambda:state['requests']>=1);await asyncio.sleep(3);before=state['requests'];await asyncio.sleep(12);assert state['requests']==before and before<=8,(before,state['requests']);assert not listening(node['port']);assert json.loads((data/'usage.json').read_text())==pending
  print('PASS rejected credentials back off across WSS/HTTP; pending usage preserved and core remains stopped',flush=True)
  state['denied']=False;await wait(lambda:state['acks']>0 and listening(node['port']),80)
  print('PASS fresh authenticated configuration and accounting acknowledgment recover after cooldown',flush=True)
  state['denied']=True;await state['channels']['control'].send_json({'id':0,'event':'config','status':401,'body':None});await wait(lambda:not listening(node['port']),5)
  # A delayed old successful push cannot undo a newer revocation during cooldown.
  await state['channels']['control'].send_json({'id':0,'event':'config','status':200,'body':configuration(),'authorization_epoch':'1'});await asyncio.sleep(5);assert not listening(node['port']);before=state['requests'];await asyncio.sleep(8);assert state['requests']==before
  assert token not in (root/'agent.log').read_text();print('PASS live revocation stops core, stale push cannot restore it, no tight retry loop or credential logging; artifacts:',root,flush=True)
 finally:
  task.cancel()
  if p.poll() is None:p.terminate();await asyncio.to_thread(p.wait,15)
  for w in state['channels'].values():await w.close()
  await runner.cleanup();log.close()
asyncio.run(main())
