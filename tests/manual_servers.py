#!/usr/bin/env python3
"""Isolated lifecycle: enrollment, rebind fencing, inventory and retirement scope."""
import pathlib,re,uuid,concurrent.futures
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
def config(result):
 url=re.search(r"'(https?://[^']+/install/[a-f0-9]+/install.sh)'",result['command']).group(1)
 script=urllib.request.urlopen(url).read().decode()
 assert 'YJVIst/Astriva-node' in script and '/astriva-agent-linux-' not in script
 c=json.loads(script.split("<<'ASTRIVA_CONFIG'\n")[1].split('\nASTRIVA_CONFIG')[0]);return c,url

def call(c,path,body=None,status=200,extra=None):return Client().call('/agent/'+path,'POST' if body is not None else 'GET',body,status,headers={'Authorization':'Bearer '+c['token'],**(extra or {})})[0]
def beat(c,ip=None):
 b=dict(version='0.10.3',core_version='1.14.4-yjunit.5',xray_version='26.10.29-yjunit.1',revision='',running=True,error='',usage=[])
 if ip:b['inventory']=dict(interfaces=[dict(name='eth0',addresses=[ip])],public_ip=ip,provider='Fixture ISP',asn=64500,checked_at=int(time.time()),public_detected=True)
 return call(c,'heartbeat',b)
try:
 start();a=Client();a.login(email,secret)
 a.call('/admin/servers','POST',dict(name='legacy',host='192.0.2.1',ssh_port=22),422)
 r=a.call('/admin/servers','POST',dict(name='manual',enable_bbr=True))[0];sid=r['id'];c,url=config(r);assert c['enable_bbr']
 a.call(f'/admin/servers/{sid}/bootstrap','POST',{},405)
 a.call('/admin/servers','POST',dict(name='second'))
 assert len(a.call('/admin/servers')[0]['items'])==2
 assert all('ssh_port' not in s and 'fingerprint' not in s and 'token_hash' not in s for s in a.call('/admin/servers')[0]['items'])
 beat(c,'192.0.2.10')
 try:urllib.request.urlopen(url);raise AssertionError('ticket survived first heartbeat')
 except urllib.error.HTTPError as e:assert e.code==400
 passed('manual-only enrollment, private 10-minute ticket consumed by first heartbeat, hidden SSH fields, independent binary source')
 sql(f"INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit) VALUES(100,'fixture',30,1000000,0); INSERT INTO users(id,email,name,password_hash) VALUES(200,'fixture@example.test','fixture',(SELECT password_hash FROM users WHERE id=1)); INSERT INTO grants(id,user_id,plan_id,quota_bytes,expires_at) VALUES(300,200,100,1000000,now()+interval '1 day'); INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain) VALUES(1000,{sid},'literal','192.0.2.10',20443,'node.example.test','acme','node.example.test'),(1001,{sid},'domain','node.example.test',20444,'node.example.test','acme','node.example.test'); INSERT INTO node_plans VALUES(1000,100),(1001,100);")
 a.call(f'/admin/servers/{sid}','DELETE',status=400)
 old=call(c,'config');assert len(old['nodes'])==2
 beat(c,'192.0.2.20');assert sql('SELECT address FROM nodes WHERE id=1000')=='192.0.2.20';assert sql('SELECT address FROM nodes WHERE id=1001')=='node.example.test'
 a.call(f'/admin/servers/{sid}','PUT',{'name':'renamed'})
 assert a.call('/admin/servers')[0]['items'][0]['name']=='renamed'
 nodes=a.call('/admin/nodes')[0]['items'];assert nodes[0]['server_online'] and nodes[0]['server_enabled']
 passed('network changes update tracked literal addresses, preserve custom DNS/SNI and expose parent server state')
 # In-flight admission must observe token rotation after waiting for its user lock.
 pe={**env,'PGPASSWORD':urllib.parse.unquote(dsn.password)}
 block=subprocess.Popen(['psql','-h',dsn.hostname,'-p',str(dsn.port or 5432),'-U',urllib.parse.unquote(dsn.username),'-d',dsn.path[1:],'-X','-At'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,env=pe)
 block.stdin.write("BEGIN; SELECT pg_advisory_xact_lock(-200); SELECT 'locked';\n");block.stdin.flush()
 while block.stdout.readline().strip()!='locked':pass
 with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
  request=pool.submit(call,c,'device-admit',dict(node_id=1000,grant_id=300,ip='198.51.100.1'))
  for _ in range(100):
   if int(sql("SELECT count(*) FROM pg_stat_activity WHERE datname=current_database() AND wait_event='advisory'")):break
   time.sleep(.01)
  else:raise AssertionError('admission did not reach wait')
  replacement=a.call(f'/admin/servers/{sid}/failover','POST',{})[0]
  block.stdin.write('ROLLBACK;\n\\q\n');block.stdin.flush();block.wait(timeout=5)
  assert request.result()['allowed'] is False
 new,_=config(replacement)
 for path in ('config','update','retirement'):call(c,path,status=401)
 call(c,'devices',{'devices':[]},401)
 restored=call(new,'config');assert [n['id'] for n in restored['nodes']]==[n['id'] for n in old['nodes']]
 assert restored['nodes'][0]['users']==old['nodes'][0]['users']
 beat(new,'192.0.2.30');assert sql('SELECT address FROM nodes WHERE id=1000')=='192.0.2.30'
 assert sql('SELECT count(*) FROM node_plans')=='2'
 passed('failover preserves node identities, users and plan bindings; old credential fenced including blocked admission')
 # Online deletion refuses to promise cleanup if the updater cannot deliver it.
 a.call(f'/admin/servers/{sid}?force=true','DELETE',status=400)
 call(new,'update',extra={'X-Astriva-Updater-Version':'0.12.1','X-Astriva-Arch':'amd64','X-Astriva-Features':'retirement-v1,node-repository-v1'})
 result=a.call(f'/admin/servers/{sid}?force=true','DELETE')[0];assert result['cleanup']=='pending' and result['deleted_nodes']==2
 task=call(new,'retirement')['task'];assert task['action']=='uninstall'
 for path in ('config','update'):call(new,path,status=401)
 call(new,'retirement/'+str(uuid.uuid4()),{'state':'succeeded','message':''},401)
 call(new,'retirement/'+task['id'],{'state':'succeeded','message':'test receipt'})
 call(new,'retirement',status=401)
 assert sql('SELECT count(*) FROM nodes WHERE NOT deleted')=='0' and sql('SELECT count(*) FROM node_plans')=='0'
 second=a.call('/admin/servers')[0]['items'][0]['id'];assert a.call(f'/admin/servers/{second}','DELETE')[0]['cleanup']=='offline_revoked'
 passed('force-delete removes node access, online cleanup credentials have receipt-only scope; offline delete never claims remote uninstall')
 print('Lifecycle checks:',len(checks),'Artifacts:',root)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
