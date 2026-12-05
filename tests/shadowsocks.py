#!/usr/bin/env python3
"""AnyTLS regressions + SS2022 authorization, subscriptions and real agent tests.
Use a dedicated *_test DB. For actual traffic, provide ASTRIVA_TEST_AGENT,
ASTRIVA_TEST_CORE, and ASTRIVA_TEST_AGENT_ORIGIN (trusted HTTPS proxy to this test panel).
"""
from enrollment import renew
import runpy,pathlib,json,os,subprocess,urllib.request,urllib.parse,base64,time,copy,socket,threading,http.server,hashlib
n=runpy.run_path(str(pathlib.Path(__file__).with_name('network.py')))
start=n['start'];state=start.__globals__;Client=n['Client'];sql=n['sql'];root=n['root'];passed=n['passed'];original=n['scope'];processes=[]
methods=['2022-blake3-aes-128-gcm','2022-blake3-aes-256-gcm','2022-blake3-chacha20-poly1305']
def get_sub(url,fmt='sing-box'):return json.load(urllib.request.urlopen(url+'?format='+fmt))
try:
 state['log']=(root/'shadowsocks-server.log').open('w');start();sql('DELETE FROM rate_limits;');a=Client();a.login(original['email'],original['secret']);u=Client();u.login('user@example.test',original['newpw']);uid=u.call('/me')[0]['user']['id']
 plan=a.call('/admin/plans','POST',dict(name='SS2022',description='isolated',price_cents=900,duration_days=30,traffic_bytes=1024**3,enabled=True))[0]['id']
 sid=a.call('/admin/servers','POST',dict(name='SS isolated'))[0]['id']
 config=renew(a,sid);headers={'Authorization':'Bearer '+config['token']};specs={}
 for i,method in enumerate(methods):
  for j,obfs in enumerate(['none','http']):
   b=dict(protocol='shadowsocks',name=method+' '+obfs,server_id=sid,address='127.0.0.1',port=24000+i*2+j,ss_method=method,transport='tcp',ss_obfs=obfs,ss_host='example.com' if j else '',enabled=True,plan_ids=[plan],multiplier=1.5)
   nid=a.call('/admin/nodes','POST',b)[0]['id'];specs[nid]=b
 for changes in [dict(ss_method='aes-128-gcm'),dict(transport='udp'),dict(ss_obfs='tls'),dict(ss_obfs='http',ss_host='bad\r\nHost: injected'),dict(ss_obfs='http',ss_host='https://example.com'),dict(ss_obfs='http',ss_host=''),dict(port=19092),dict(protocol='xray'),dict(plan_ids=[])]:
  a.call('/admin/nodes','POST',{**b,'port':24100,**changes},400)
 grant=a.call('/admin/grants','POST',dict(user_id=uid,plan_id=plan))[0]['id'];account=u.call('/subscription')[0];url=account['url'];assert len(account['nodes'])==6
 assert all(set(x)=={'id','name','online','protocol','multiplier'} and x['protocol']=='Shadowsocks' for x in account['nodes'])
 rows=a.call('/admin/nodes')[0]['items'];assert all('ss_server_key' not in x and 'private_key' not in x for x in rows)
 assert sql("SELECT count(*) FROM nodes WHERE protocol='shadowsocks' AND (ss_server_key NOT LIKE 'v1:%' OR certificate<>'' OR private_key<>'' OR cert_mode<>'none')")=='0'
 desired=a.call('/agent/config',headers=headers)[0];nodes=desired['nodes'];outs=[x for x in get_sub(url)['outbounds'] if x['type']=='shadowsocks'];clash=get_sub(url,'clash')['proxies']
 assert len(nodes)==len(outs)==len(clash)==6
 for i,(wire,out,cm) in enumerate(zip(nodes,outs,clash)):
  assert wire['protocol']=='shadowsocks' and wire['users'][0]['grant_id']==grant and out['method']==wire['ss_method']
  key=wire['users'][0]['password'];expected=key if 'chacha' in wire['ss_method'] else wire['ss_server_key']+':'+key
  assert out['password']==cm['password']==expected and out['network']=='tcp' and cm['udp'] is False
  assert len(base64.b64decode(key))==(16 if '128' in wire['ss_method'] else 32)
  if i%2:assert out['plugin_opts']=='obfs=http;obfs-host=example.com' and cm['plugin-opts']=={'mode':'http','host':'example.com'}
  else:assert 'plugin' not in out and 'plugin' not in cm
 for i in range(0,6,2):assert nodes[i]['users'][0]['password']==nodes[i+1]['users'][0]['password']
 raw=urllib.request.urlopen(url+'?format=base64').read();uris=base64.b64decode(raw).decode().splitlines();assert len(uris)==6
 for address in (url, url+'?format=v2rayng'):
  request=urllib.request.Request(address,headers={'User-Agent':'v2rayNG/2.3.13'})
  with urllib.request.urlopen(request) as response:
   assert response.headers.get_content_type()=='text/plain'
   assert response.headers['X-Astriva-Excluded-Nodes']=='0'
   assert base64.b64decode(response.read(),validate=True).decode().splitlines()==uris
 for uri,out in zip(uris,outs):
  p=urllib.parse.urlsplit(uri);assert p.scheme=='ss' and urllib.parse.unquote(p.username)==out['method'] and urllib.parse.unquote(p.password)==out['password'];assert bool(urllib.parse.parse_qs(p.query).get('plugin'))==('plugin' in out)
 passed('v2rayNG automatic and explicit subscriptions match Base64 for all six SS2022 credential and obfuscation combinations')
 for fmt in ['stash','surge','surfboard']:
  response=urllib.request.urlopen(url+'?format='+fmt);raw=response.read().decode();assert response.headers['x-astriva-excluded-nodes']=='2'
  assert '2022-blake3-chacha20-poly1305' not in raw
  if fmt=='stash':
   value=json.loads(raw);assert len(value['proxies'])==4 and all(x['password']==clash[i]['password'] for i,x in enumerate(value['proxies']))
  else:
   assert raw.count(' = ss, ')==4 and raw.count('obfs=http')==2
   for cm in clash[:4]:assert 'password='+cm['password'] in raw
 mihomo=os.environ.get('ASTRIVA_TEST_MIHOMO')
 if mihomo:
  cfg=root/'profile-mihomo.json';cfg.write_text(json.dumps(get_sub(url,'clashmeta')))
  subprocess.run([mihomo,'-t','-f',str(cfg),'-d',str(root/'mihomo-profile')],check=True,capture_output=True)
 passed('Stash/Surge/Surfboard filter unsupported ciphers, preserve multi-user keys/HTTP obfuscation; full Mihomo profile validates')
 passed('six SS2022 algorithm/obfuscation combinations, protocol-specific validation, secret isolation and three subscription formats')
 # Editing a node retains its key; unknown protocols are rejected.
 nid=next(iter(specs));before=nodes[0]['ss_server_key'];a.call('/admin/nodes/'+str(nid),'PUT',{**specs[nid],'name':'SS renamed'});assert a.call('/agent/config',headers=headers)[0]['nodes'][0]['ss_server_key']==before
 a.call('/admin/nodes/'+str(nid),'PUT',n['node'](sid,plan,'wrong protocol',protocol='unknown'),400)
 # Retain a fixture for browser verification without exporting credentials to the repository.
 (root/'shadowsocks-fixture.json').write_text(json.dumps({'root':str(root),'admin_email':original['email'],'admin_password':original['secret'],'user_email':'user@example.test','user_password':original['newpw'],'server_id':sid,'plan_id':plan,'nodes':list(specs)}))
 core=os.environ.get('ASTRIVA_TEST_CORE');agent=os.environ.get('ASTRIVA_TEST_AGENT');agent_origin=os.environ.get('ASTRIVA_TEST_AGENT_ORIGIN')
 if core:
  p=root/'ss-sub.json';p.write_text(json.dumps(get_sub(url)));subprocess.run([core,'check','-c',str(p)],check=True,capture_output=True)
 if core and agent and agent_origin:
  config.update(controller=agent_origin,core_path=str(pathlib.Path(core).resolve()),data_dir=str(root/'agent-data'),stats_port=19091);p=root/'agent.json';p.write_text(json.dumps(config));p.chmod(0o600)
  old_core=os.environ.get('ASTRIVA_TEST_OLD_CORE')
  if old_core:
   old={**config,'core_path':str(pathlib.Path(old_core).resolve())};old_file=root/'old-core-agent.json';old_file.write_text(json.dumps(old));old_log=(root/'old-core-agent.log').open('w')
   old_agent=subprocess.Popen([agent,'--config',str(old_file)],stdout=old_log,stderr=old_log)
   try:
    for _ in range(60):
     st=next(x for x in a.call('/admin/servers')[0]['items'] if x['id']==sid)
     if 'core revision 2' in st['last_error']:break
     time.sleep(.2)
    assert not st['running'] and 'core revision 2' in st['last_error'],st['last_error']
    try:sock=socket.create_connection(('127.0.0.1',24000),.2)
    except OSError:pass
    else:sock.close();raise AssertionError('Old core started a Shadowsocks listener without admission support')
   finally:old_agent.terminate();old_agent.wait(timeout=10);old_log.close()
   passed('older core is rejected before exposing a Shadowsocks listener without the required admission hooks')
  log=(root/'agent.log').open('w');agent_process=subprocess.Popen([agent,'--config',str(p)],stdout=log,stderr=log);processes.append(agent_process)
  def wait_config():
   for _ in range(80):
    st=next(x for x in a.call('/admin/servers')[0]['items'] if x['id']==sid)
    if st['running'] and st['applied_revision']==st['desired_revision'] and st['last_seen']:return
    if agent_process.poll() is not None:raise AssertionError('agent exited: '+(root/'agent.log').read_text()[-1000:])
    time.sleep(.25)
   raise AssertionError('agent did not converge: '+(root/'agent.log').read_text()[-1000:])
  wait_config()
  # Explicit test-only public-looking destination, answered by local loopback binding.
  # It avoids modifying the agent's private-address reject rule.
  destination=os.environ['ASTRIVA_TEST_ECHO_ADDRESS'];echo_port=18994
  class Echo(http.server.BaseHTTPRequestHandler):
   def do_GET(self):
    if self.client_address[0] not in ['127.0.0.1',destination]:self.send_error(403);return
    self.send_response(200);self.send_header('Content-Length','262144');self.end_headers();self.wfile.write(b'D'*262144)
   def do_POST(self):
    size=int(self.headers.get('Content-Length','0'))
    if self.client_address[0] not in ['127.0.0.1',destination] or size>1048576:self.send_error(403);return
    data=self.rfile.read(size);self.send_response(200);self.send_header('Content-Length','64');self.end_headers();self.wfile.write(hashlib.sha256(data).hexdigest().encode())
   def log_message(self,*a):pass
  echo=http.server.ThreadingHTTPServer(('0.0.0.0',echo_port),Echo);threading.Thread(target=echo.serve_forever,daemon=True).start()
  def request(out,success=True):
   value={'log':{'level':'error'},'inbounds':[{'type':'mixed','listen':'127.0.0.1','listen_port':18090}],'outbounds':[out],'route':{'final':out['tag']}}
   p=root/'client.json';p.write_text(json.dumps(value));lf=(root/'clients.log').open('a');client=subprocess.Popen([core,'run','-c',str(p)],stdout=lf,stderr=lf)
   try:
    for _ in range(50):
     try:sock=socket.create_connection(('127.0.0.1',18090),.1);sock.close();break
     except OSError:time.sleep(.05)
    cmd=['curl','--noproxy','','--proxy','http://127.0.0.1:18090','--max-time','3','-fsS',f'http://{destination}:{echo_port}/']
    response=subprocess.run(cmd,capture_output=True)
    if success:
     assert response.returncode==0 and response.stdout==b'D'*262144,response.stderr.decode()
     payload=b'U'*131072;response=subprocess.run(cmd+['--data-binary','@-'],input=payload,capture_output=True);assert response.returncode==0 and response.stdout.decode()==hashlib.sha256(payload).hexdigest()
    else:assert response.returncode!=0,'Invalid connection was accepted'
   finally:client.terminate();client.wait(timeout=8);lf.close()
  for out in outs:request(out)
  mihomo=os.environ.get('ASTRIVA_TEST_MIHOMO')
  if mihomo:
   for proxy in clash:
    value={'mixed-port':18091,'allow-lan':False,'log-level':'error','proxies':[proxy],'proxy-groups':[{'name':'PROXY','type':'select','proxies':[proxy['name']]}],'rules':['MATCH,PROXY']}
    file=root/'mihomo.json';file.write_text(json.dumps(value));lf=(root/'mihomo.log').open('a');client=subprocess.Popen([mihomo,'-f',str(file),'-d',str(root/'mihomo')],stdout=lf,stderr=lf)
    try:
     for _ in range(50):
      try:sock=socket.create_connection(('127.0.0.1',18091),.1);sock.close();break
      except OSError:time.sleep(.05)
     response=subprocess.run(['curl','--noproxy','','--proxy','http://127.0.0.1:18091','--max-time','5','-fsS',f'http://{destination}:{echo_port}/'],capture_output=True)
     assert response.returncode==0 and response.stdout==b'D'*262144,(proxy['cipher'],proxy.get('plugin'),response.stderr.decode())
    finally:client.terminate();client.wait(timeout=8);lf.close()
   passed('independent Mihomo client connects using all six emitted Clash subscription configurations')
  for out in outs:
   bad=copy.deepcopy(out);parts=bad['password'].split(':');parts[-1]=base64.b64encode(os.urandom(16 if '128' in bad['method'] else 32)).decode();bad['password']=':'.join(parts);request(bad,False)
  for out in outs[1::2]:bad=copy.deepcopy(out);bad['plugin_opts']='obfs=http;obfs-host=wrong.test';request(bad,False)
  for _ in range(50):
   totals=json.loads(sql(f"SELECT json_build_object('upload',upload,'download',download) FROM grants WHERE id={grant}"))
   if totals['upload']>0 and totals['download']>=6*262144*1.5:break
   time.sleep(.2)
  assert totals['upload']>0 and totals['download']>=6*262144*1.5,totals
  assert sql(f'SELECT count(DISTINCT node_id) FROM usage_cursors WHERE server_id={sid} AND grant_id={grant}')=='6'
  passed('real Rust agent + core, all six encrypted TCP downloads/uploads, wrong key/HTTP Host rejection and per-node multiplier metering')
  sql(f"UPDATE users SET device_limit=1 WHERE id={uid}")
  bad=copy.deepcopy(outs[0]);bad['inet4_bind_address']='127.0.0.2';request(bad,False)
  request(outs[0]);sql(f"UPDATE users SET device_limit=NULL WHERE id={uid}")
  a.call('/admin/access-rules/0','PUT',dict(name='SS test audit',kind='port',values=[str(echo_port)],node_ids=list(specs),enabled=True))
  a.call('/agent/config',headers=headers);wait_config()
  for out in outs:request(out,False)
  sql("DELETE FROM access_rules WHERE name='SS test audit'");a.call('/agent/config',headers=headers);wait_config()
  for out in outs:request(out)
  passed('Shadowsocks device-limit rejection and port audit apply to all six configurations')
  # Rotation revokes cached keys; fresh subscriptions work again.
  u.call('/subscription/rotate','POST',{});url2=u.call('/subscription')[0]['url'];a.call('/agent/config',headers=headers);wait_config()
  for out in outs:request(out,False)
  for out in [x for x in get_sub(url2)['outbounds'] if x['type']=='shadowsocks']:request(out)
  passed('subscription/password rotation revokes all six cached credentials and fresh configurations reconnect')
  fresh=[x for x in get_sub(url2)['outbounds'] if x['type']=='shadowsocks']
  a.call('/admin/grants/'+str(grant),'DELETE');empty=a.call('/agent/config',headers=headers)[0];assert all(not v['users'] for v in empty['nodes']);wait_config()
  for out in fresh:request(out,False)
  # A server key alone must not become a shared fallback account when all users are revoked.
  for out in fresh[:4]:
   bad=copy.deepcopy(out);bad['password']=bad['password'].split(':')[0];request(bad,False)
  passed('revoked grants and empty user lists reject every algorithm; AES server keys cannot become fallback users')
  echo.shutdown()
 print('Shadowsocks test artifacts:',root)
finally:
 for p in processes:
  if p.poll() is None:p.terminate();p.wait(timeout=10)
 p=state['process']
 if p and p.poll() is None:p.terminate();p.wait(timeout=10)
