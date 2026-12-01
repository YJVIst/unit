#!/usr/bin/env python3
"""Exercise a real Agent/core against a loopback HTTPS controller.
Usage: agent_reporting.py AGENT CORE
Provide ASTRIVA_TEST_SMTP_NAME/CERT/KEY for a trusted certificate whose name
resolves to 127.0.0.1. Uses no production controller or node credentials.
"""
from pathlib import Path
import base64,http.server,json,os,shutil,socket,ssl,subprocess,sys,tempfile,threading,time,uuid
os.umask(0o077)
r=Path(tempfile.mkdtemp(prefix='astriva-agent-reporting-'))
agent,core=map(lambda x:str(Path(x).resolve()),sys.argv[1:3])
host=os.environ['ASTRIVA_TEST_SMTP_NAME'];assert socket.gethostbyname(host)=='127.0.0.1'
for port in [19091,19092]:
 with socket.socket() as sock:
  sock.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1);sock.bind(('127.0.0.1',port))
with socket.socket() as sock:sock.bind(('127.0.0.1',0));port=sock.getsockname()[1]
node=dict(id=1,name='isolated-test',protocol='shadowsocks',port=port,ss_method='2022-blake3-aes-128-gcm',ss_server_key=base64.b64encode(os.urandom(16)).decode(),ss_obfs='none',ss_host='',multiplier_bps=10000,server_name='',cert_mode='none',cert_domain='',acme_email='',certificate='',private_key='',padding=[],users=[],rules=[])
state={'status':200,'config_status':200,'heartbeats':[],'cached':0,'ack':True};token='a'*64;processes=[]
class Handler(http.server.BaseHTTPRequestHandler):
 def do_GET(self):
  assert self.headers.get('Authorization')=='Bearer '+token
  if state['config_status']!=200:self.send_response(state['config_status']);self.end_headers();return
  if self.headers.get('If-None-Match')=='regression':state['cached']+=1;self.send_response(304);self.end_headers();return
  body=json.dumps(dict(revision='regression',lease_seconds=60,nodes=[node])).encode();self.send_response(200);self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body)
 def do_POST(self):
  assert self.headers.get('Authorization')=='Bearer '+token
  body=json.loads(self.rfile.read(int(self.headers.get('Content-Length',0))))
  if self.path.endswith('/heartbeat'):state['heartbeats'].append(body);status=state['status'];value={'ok':status==200 and state['ack']}
  elif self.path.endswith('/devices'):status=200;value={'denied':[]}
  else:status=200;value={'allowed':False}
  raw=json.dumps(value).encode();self.send_response(status);self.send_header('Content-Length',str(len(raw)));self.end_headers();self.wfile.write(raw)
 def log_message(self,*args):pass
server=http.server.ThreadingHTTPServer(('127.0.0.1',0),Handler)
ctx=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);ctx.load_cert_chain(os.environ['ASTRIVA_TEST_SMTP_CERT'],os.environ['ASTRIVA_TEST_SMTP_KEY']);server.socket=ctx.wrap_socket(server.socket,server_side=True)
threading.Thread(target=server.serve_forever,daemon=True).start()
def wait(fn,seconds=20):
 end=time.monotonic()+seconds
 while time.monotonic()<end:
  if fn():return
  time.sleep(.1)
 raise AssertionError('Agent state timeout')
def start(name):
 d=r/name;d.mkdir(exist_ok=True);(d/'data').mkdir(exist_ok=True)
 config=d/'agent.json';config.write_text(json.dumps(dict(controller=f'https://{host}:{server.server_port}',token=token,core_path=core,data_dir=str(d/'data'),stats_port=19091)))
 log=(d/'agent.log').open('w');p=subprocess.Popen([agent,'--config',str(config)],env={**os.environ,'NO_PROXY':host,'no_proxy':host},stdout=log,stderr=log);processes.append((p,log));return p,d
try:
 for fail in [False,True]:
  name='corrupt-backup-blocked' if fail else 'corrupt';d=r/name;(d/'data').mkdir(parents=True)
  original=b'[{"upload":1048576,';(d/'data/usage.json').write_bytes(original)
  if fail:
   for ts in range(int(time.time())-2,int(time.time())+15):(d/'data'/f'usage-corrupt-{ts}.json').mkdir()
  before=len(state['heartbeats']);p,d=start(name);assert p.wait(timeout=10)!=0
  assert (d/'data/usage.json').read_bytes()==original and len(state['heartbeats'])==before
 print('PASS corrupt journals fail closed; original bytes remain intact even with blocked backup paths',flush=True)
 state['status']=400
 d=r/'rejections';(d/'data').mkdir(parents=True)
 pending=[dict(run_id=str(uuid.uuid4()),grant_id=1,node_id=1,multiplier_bps=10000,upload=1048576,download=0)]
 (d/'data/usage.json').write_text(json.dumps(pending));p,d=start('rejections')
 wait(lambda:len(state['heartbeats'])>=3)
 assert not any(x['running'] for x in state['heartbeats'])
 assert '400' in state['heartbeats'][-1]['error'] and json.loads((d/'data/usage.json').read_text())==pending
 state['status']=200;state['ack']=False;before=len(state['heartbeats'])
 wait(lambda:len(state['heartbeats'])>=before+3)
 assert not state['heartbeats'][-1]['running'] and json.loads((d/'data/usage.json').read_text())==pending
 assert '未确认' in state['heartbeats'][-1]['error']
 state['ack']=True;wait(lambda:state['heartbeats'][-1]['running'] and not state['heartbeats'][-1]['error'])
 # ACK-only compaction is deferred; replay remains safe until the next checkpoint.
 wait(lambda:json.loads((d/'data/usage.json').read_text())==[],35)
 # A running core also stops on rejection, without a successful config masking it.
 for status in [400,403]:
  state['status']=status;start_index=len(state['heartbeats'])
  wait(lambda:len(state['heartbeats'])>=start_index+3 and not state['heartbeats'][-1]['running'])
  assert str(status) in state['heartbeats'][-1]['error']
  state['status']=200;wait(lambda:state['heartbeats'][-1]['running'] and not state['heartbeats'][-1]['error'])
 print('PASS rejected reports prevent startup/stop running core, retain pending usage and recover only after acknowledgement',flush=True)
 state['status']=503;cached=state['cached'];begin=time.monotonic()
 wait(lambda:not state['heartbeats'][-1]['running'] and time.monotonic()-begin>55,80)
 assert '503' in state['heartbeats'][-1]['error'] and state['cached']>cached
 state['status']=200;wait(lambda:state['heartbeats'][-1]['running'] and not state['heartbeats'][-1]['error'])
 print('PASS persistent 503 expires metering lease despite configuration 304; acknowledged recovery resumes core',flush=True)
 state['config_status']=503;begin=time.monotonic()
 wait(lambda:not state['heartbeats'][-1]['running'] and time.monotonic()-begin>55,80)
 print('PASS successful heartbeat cannot extend an expired configuration lease',flush=True)
 print('Agent regression artifacts:',r,flush=True)
finally:
 for p,log in processes:
  if p.poll() is None:p.terminate();p.wait(timeout=15)
  log.close()
 server.shutdown();server.server_close()
