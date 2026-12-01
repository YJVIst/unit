#!/usr/bin/env python3
"""Real agent + core over three trusted WSS lanes; no production controller or DB."""
import asyncio,base64,json,os,pathlib,socket,ssl,subprocess,sys,tempfile,time,uuid
from aiohttp import web,ClientSession,UnixConnector
os.umask(0o077)
root=pathlib.Path(tempfile.mkdtemp(prefix='astriva-wss-agent-'));host=os.environ['ASTRIVA_TEST_SMTP_NAME'];assert socket.gethostbyname(host)=='127.0.0.1'
agent,core=map(lambda p:str(pathlib.Path(p).resolve()),sys.argv[1:3]);token='a'*64
state={'channels':{},'hb':[],'delay':False,'allow':True,'push':True,'revision':'first','admissions':0,'fallbacks':0}
def port():
 with socket.socket() as s:s.bind(('127.0.0.1',0));return s.getsockname()[1]
node={'id':1,'name':'fixture','protocol':'shadowsocks','port':port(),'ss_method':'2022-blake3-aes-128-gcm','ss_server_key':base64.b64encode(os.urandom(16)).decode(),'ss_obfs':'none','ss_host':'','multiplier_bps':10000,'server_name':'','cert_mode':'none','cert_domain':'','acme_email':'','certificate':'','private_key':'','padding':[],'users':[],'rules':[]}
def config():return {'id':0,'event':'config','status':200,'body':{'revision':state['revision'],'lease_seconds':9,'nodes':[node]}}
def listening(p):
 try:
  with socket.create_connection(('127.0.0.1',p),timeout=.1):return True
 except OSError:return False
async def wait(fn,seconds=15):
 until=time.monotonic()+seconds
 while time.monotonic()<until:
  if fn():return
  await asyncio.sleep(.05)
 raise AssertionError('agent runtime wait timed out')
async def main():
 async def handler(request):
  assert request.headers.get('Authorization')=='Bearer '+token
  lane=request.match_info['lane']
  if lane=='control':await asyncio.sleep(.3)
  ws=web.WebSocketResponse(heartbeat=10);await ws.prepare(request);state['channels'][lane]=ws
  if lane=='control':await ws.send_json(config())
  async for m in ws:
   if m.type!=web.WSMsgType.TEXT:continue
   v=m.json();op=v['op'];status=200
   if op=='heartbeat':
    state['hb'].append(v['body'])
    if state['delay']:await asyncio.sleep(6)
    body={'ok':True}
   elif op=='devices':body={'denied':[]}
   elif op=='admit':state['admissions']+=1;body={'allowed':state['allow']}
   else:status=400;body={}
   if not ws.closed:await ws.send_json({'id':v['id'],'status':status,'body':body})
  return ws
 async def fallback(request):
  if request.method=='GET' and request.match_info['path']=='config':
   state['fallbacks']+=1;old=json.loads(json.dumps(config()['body']));await asyncio.sleep(6.5);return web.json_response(old)
  return web.json_response({'error':'HTTP deliberately unavailable'},status=503)
 app=web.Application();app.router.add_get('/api/agent/channel/{lane}',handler);app.router.add_route('*','/api/agent/{path}',fallback)
 runner=web.AppRunner(app);await runner.setup();ctx=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);ctx.load_cert_chain(os.environ['ASTRIVA_TEST_SMTP_CERT'],os.environ['ASTRIVA_TEST_SMTP_KEY']);listen=port();site=web.TCPSite(runner,'127.0.0.1',listen,ssl_context=ctx);await site.start()
 data=root/'data';data.mkdir();path=root/'config.json';path.write_text(json.dumps({'controller':f'https://{host}:{listen}','token':token,'core_path':core,'data_dir':str(data),'stats_port':19091}))
 log=(root/'agent.log').open('w');p=subprocess.Popen([agent,'--config',str(path)],env={**os.environ,'NO_PROXY':host,'no_proxy':host},stdout=log,stderr=log)
 async def refresh():
  while True:
   await asyncio.sleep(3)
   if state['push'] and 'control' in state['channels'] and not state['channels']['control'].closed:await state['channels']['control'].send_json(config())
 refresher=asyncio.create_task(refresh())
 try:
  await wait(lambda:len(state['channels'])==3 and listening(node['port']))
  assert (data/'admission.sock').stat().st_mode&0o777==0o600
  async with ClientSession(connector=UnixConnector(path=str(data/'admission.sock'))) as local:
   async def admit():
    async with local.post('http://localhost/admit',headers={'Authorization':'Bearer '+token},json={'grant_id':1,'node_id':1,'ip':'203.0.113.1'}) as r:assert r.status==200;return await r.json()
   assert (await admit())['allowed'];state['allow']=False;assert not (await admit())['allowed'];state['allow']=True
  print('PASS three authenticated trusted WSS lanes; private socket relay reaches fresh remote authorization and preserves explicit denial',flush=True)
  state['delay']=True;before=len(state['hb']);await wait(lambda:len(state['hb'])>before)
  old=node['port'];node['port']=port();state['revision']='changed';at=time.monotonic();await state['channels']['control'].send_json(config())
  await state['channels']['control'].send_json({'id':0,'event':'config','status':304,'revision':state['revision'],'body':None})
  await wait(lambda:listening(node['port']) and not listening(old),3)
  print('PASS configuration applies while telemetry acknowledgement is delayed:',round(time.monotonic()-at,3),'seconds',flush=True)
  state['delay']=False;state['push']=False;before=len(state['hb'])
  await asyncio.sleep(6.5);assert state['fallbacks']>=1 and listening(node['port']) and not listening(old)
  print('PASS a delayed old HTTP response cannot overwrite a newer WSS configuration; coalesced 200/304 retains the matching payload',flush=True)
  await wait(lambda:not listening(node['port']),13)
  assert len(state['hb'])>before
  print('PASS healthy WSS heartbeat and successful accounting cannot extend the nine-second configuration lease',flush=True)
  state['push']=True;await state['channels']['control'].send_json(config());await wait(lambda:listening(node['port']))
  old=state['channels']['admission'];await old.close();await wait(lambda:state['channels'].get('admission') is not old)
  assert listening(node['port'])
  print('PASS independently reconnecting admission channel does not tear down a healthy core/configuration channel',flush=True)
  raw=(root/'agent.log').read_text();assert token not in raw
  print('Agent WSS artifacts:',root,flush=True)
 finally:
  refresher.cancel()
  if p.poll() is None:p.terminate();await asyncio.to_thread(p.wait,15)
  for ws in state['channels'].values():await ws.close()
  await runner.cleanup();log.close()
asyncio.run(main())
