#!/usr/bin/env python3
"""Real AnyTLS stream admission against a fault-injected loopback HTTPS controller.
Usage: admission_core.py CORE [--baseline]
No production credentials, databases, nodes, or system trust store changes.
"""
from pathlib import Path
import base64,http.server,json,os,socket,ssl,subprocess,sys,tempfile,threading,time,uuid
os.umask(0o077)
core=str(Path(sys.argv[1]).resolve());baseline='--baseline' in sys.argv[2:]
root=Path(tempfile.mkdtemp(prefix='astriva-admission-'));processes=[]
cert=root/'cert.pem';key=root/'key.pem'
subprocess.run(['openssl','req','-x509','-newkey','rsa:2048','-nodes','-keyout',str(key),'-out',str(cert),'-days','1','-subj','/CN=127.0.0.1','-addext','subjectAltName=IP:127.0.0.1'],check=True,capture_output=True)
state={'mode':'allow','calls':0};token=uuid.uuid4().hex+uuid.uuid4().hex
class Controller(http.server.BaseHTTPRequestHandler):
 def log_message(self,*args):pass
 def do_POST(self):
  assert self.headers.get('Authorization')=='Bearer '+token
  value=json.loads(self.rfile.read(int(self.headers['Content-Length'])));assert value=={'grant_id':1,'node_id':1,'ip':'127.0.0.1'}
  state['calls']+=1;mode=state['mode'];status=200;body={'allowed':True}
  if mode=='transient' and state['calls']==1:status=503;body={'error':'temporary failure'}
  elif mode=='disconnect' and state['calls']==1:
   self.connection.shutdown(socket.SHUT_RDWR);self.connection.close();return
  elif mode=='timeout' and state['calls']==1:time.sleep(5.3)
  elif mode=='outage':status=503;body={'error':'temporary failure'}
  elif mode=='deny':body={'allowed':False,'reason':'device_limit'}
  elif mode=='revoked':body={'allowed':False,'reason':'authorization_unavailable'}
  elif mode=='unauthorized':status=401;body={'error':'unauthorized'}
  elif mode=='malformed':body={'unexpected':True}
  raw=json.dumps(body).encode();self.send_response(status);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(raw)));self.end_headers()
  try:self.wfile.write(raw)
  except (BrokenPipeError,ConnectionResetError,ssl.SSLError):pass
class Echo(http.server.BaseHTTPRequestHandler):
 def log_message(self,*args):pass
 def do_GET(self):
  raw=b'admission-confirmed-'+b'x'*65536;self.send_response(200);self.send_header('Content-Length',str(len(raw)));self.end_headers();self.wfile.write(raw)
controller=http.server.ThreadingHTTPServer(('127.0.0.1',0),Controller);ctx=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);ctx.load_cert_chain(cert,key);controller.socket=ctx.wrap_socket(controller.socket,server_side=True)
echo=http.server.ThreadingHTTPServer(('127.0.0.1',0),Echo)
for s in [controller,echo]:threading.Thread(target=s.serve_forever,daemon=True).start()
def port():
 with socket.socket() as s:s.bind(('127.0.0.1',0));return s.getsockname()[1]
nodeport,clientport=port(),port();password=uuid.uuid4().hex
node={'log':{'level':'warn'},'inbounds':[{'type':'anytls','tag':'node-1','listen':'127.0.0.1','listen_port':nodeport,'users':[{'name':'g-1-n-1-m-10000','password':password}],'tls':{'enabled':True,'certificate_path':str(cert),'key_path':str(key)}}],'outbounds':[{'type':'direct','tag':'direct'}]}
client={'log':{'level':'warn'},'inbounds':[{'type':'mixed','listen':'127.0.0.1','listen_port':clientport}],'outbounds':[{'type':'anytls','tag':'proxy','server':'127.0.0.1','server_port':nodeport,'password':password,'tls':{'enabled':True,'server_name':'127.0.0.1','certificate_path':str(cert)}}]}
if '--shadowsocks' in sys.argv[2:]:
 serverkey=base64.b64encode(os.urandom(16)).decode();password=base64.b64encode(os.urandom(16)).decode()
 node['inbounds']=[{'type':'shadowsocks','tag':'node-1','listen':'127.0.0.1','listen_port':nodeport,'method':'2022-blake3-aes-128-gcm','password':serverkey,'network':'tcp','users':[{'name':'g-1-n-1-m-10000','password':password}]}]
 client['outbounds']=[{'type':'shadowsocks','tag':'proxy','server':'127.0.0.1','server_port':nodeport,'method':'2022-blake3-aes-128-gcm','password':serverkey+':'+password}]
def start(name,config,env,listen):
 p=root/(name+'.json');p.write_text(json.dumps(config));log=(root/(name+'.log')).open('w');process=subprocess.Popen([core,'run','-c',str(p)],env=env,stdout=log,stderr=log);processes.append((process,log))
 for _ in range(60):
  assert process.poll() is None,name+' exited'
  try:
   with socket.create_connection(('127.0.0.1',listen),.2):return
  except OSError:time.sleep(.1)
 raise AssertionError(name+' did not listen')
def request(mode,allowed):
 state.update(mode=mode,calls=0);at=time.monotonic();r=subprocess.run(['curl','--noproxy','','-fsS','--max-time','12','--proxy',f'http://127.0.0.1:{clientport}',f'http://127.0.0.1:{echo.server_port}/'],capture_output=True)
 assert (r.returncode==0)==allowed,(mode,r.returncode,r.stderr[:200])
 if allowed:assert r.stdout==b'admission-confirmed-'+b'x'*65536
 assert time.monotonic()-at<11,mode
 return state['calls']
try:
 start('node',node,{**os.environ,'SSL_CERT_FILE':str(cert),'NO_PROXY':'127.0.0.1','no_proxy':'127.0.0.1','YJUNIT_ADMISSION_URL':f'https://127.0.0.1:{controller.server_port}/admit','YJUNIT_AGENT_TOKEN':token},nodeport)
 env={**os.environ};env.pop('YJUNIT_ADMISSION_URL',None);env.pop('YJUNIT_AGENT_TOKEN',None);start('client',client,env,clientport)
 assert request('allow',True)==1
 assert request('transient',not baseline)==(1 if baseline else 2)
 assert request('allow',True)==1
 if baseline:
  assert 'Astriva device admission denied' in (root/'client.log').read_text()
  print('REPRODUCED: a single temporary HTTPS 503 causes remote:Astriva device admission denied on an otherwise working AnyTLS session',flush=True)
 else:
  assert request('disconnect',True)==2
  if '--shadowsocks' in sys.argv[2:]:assert request('timeout',True)==2
  else:
   before=time.monotonic();assert request('timeout',False)==1
   assert time.monotonic()-before<3,'AnyTLS admission exceeded the SYN budget'
   assert request('allow',True)==1
  for mode in ['deny','revoked','unauthorized','malformed']:assert request(mode,False)==1,mode
  assert request('outage',False)==2
  assert request('allow',True)==1
  log=(root/'client.log').read_text()+(root/'node.log').read_text();assert 'Astriva device admission unavailable' in log and 'Astriva device admission denied' in log
  assert token not in log and password not in log
  print('PASS real proxy streams: transient failure retries once, explicit denial/auth failure/malformed response fail closed, persistent outage stays blocked, recovery succeeds, and diagnostics contain no secrets',flush=True)
 print('Artifacts:',root,flush=True)
finally:
 for p,log in reversed(processes):
  if p.poll() is None:p.terminate();p.wait(timeout=10)
  log.close()
 for s in [controller,echo]:s.shutdown();s.server_close()
