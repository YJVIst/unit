#!/usr/bin/env python3
"""Runs identity regressions, then real-PostgreSQL node/package authorization tests.
Same isolated *_test database safeguards as api.py. No live SSH provisioning.
"""
from enrollment import renew
import runpy,pathlib,sys,json,uuid,hashlib,urllib.request,urllib.error,subprocess,os,concurrent.futures
scope=runpy.run_path(str(pathlib.Path(__file__).with_name('api.py')))
start=scope['start'];state=start.__globals__;Client=scope['Client'];sql=scope['sql'];passed=scope['passed'];origin=scope['origin'];root=scope['root'];
def sub(url,status=200):
 try:r=urllib.request.urlopen(url,timeout=15)
 except urllib.error.HTTPError as e:r=e
 raw=r.read();assert r.status==status,(r.status,raw[:100]);assert r.headers['cache-control']=='no-store';return json.loads(raw)
def node(server,plan,name,port=20443,**extra):return dict(name=name,server_id=server,address='127.0.0.1',port=port,sni='node.example.test',insecure=False,padding=[],cert_mode='self_signed',cert_domain='node.example.test',acme_email='',certificate='',private_key='',enabled=True,plan_ids=[plan],**extra)
def payload(d):return {k:d[k] for k in ['name','server_id','address','port','sni','insecure','padding','cert_mode','cert_domain','acme_email','certificate','enabled','plan_ids']}|{'private_key':''}
try:
 state['log']=(root/'network-server.log').open('w');start();sql('DELETE FROM rate_limits;');admin=Client();admin.login(scope['email'],scope['secret']);user=Client();user.login('user@example.test',scope['newpw']);uid=user.call('/me')[0]['user']['id'];
 for p in ['/admin/servers','/admin/nodes','/admin/plans','/admin/grants']:user.call(p,status=403)
 admin.call('/agent/config',status=401)
 plans=[]
 for label in ['套餐 A','套餐 B']:
  plans.append(admin.call('/admin/plans','POST',dict(name=label,description='integration test',price_cents=900,duration_days=30,traffic_bytes=2*1024*1024,enabled=True))[0]['id'])
 servers=[];agents=[]
 for i in range(3):
  sid=admin.call('/admin/servers','POST',dict(name='服务器'+str(i)))[0]['id'];token=renew(admin,sid)['token'];servers.append(sid);agents.append({'Authorization':'Bearer '+token})
 nodes=[]
 for i in range(2):nodes.append(admin.call('/admin/nodes','POST',node(servers[i],plans[0],['AnyTLS 01 · ACME','节点·1'][i]))[0]['id'])
 other=admin.call('/admin/nodes','POST',node(servers[1],plans[1],'隔离节点',20444))[0]['id']
 b=node(servers[0],plans[0],'无效填充',20445);b['padding']=['stop=-1'];admin.call('/admin/nodes','POST',b,400)
 b['padding']=[];b['plan_ids']=[];admin.call('/admin/nodes','POST',b,400)
 b['plan_ids']=[plans[0]];b['cert_mode']='uploaded';b['certificate']='invalid';b['private_key']='invalid';admin.call('/admin/nodes','POST',b,400)
 admin.call('/admin/servers/'+str(servers[0]),'DELETE',status=400)
 grant=admin.call('/admin/grants','POST',dict(user_id=uid,plan_id=plans[0]))[0]['id']
 account=user.call('/subscription')[0];assert len(account['nodes'])==2;url=account['url'];sbox=sub(url+'?format=sing-box');clash=sub(url+'?format=clash');outbounds=[x for x in sbox['outbounds'] if x['type']=='anytls'];assert len(set(n['password'] for n in outbounds))==1;password=outbounds[0]['password'];uuid.UUID(password)
 assert all(n['tls']['insecure'] is False and n['tls']['certificate'] for n in outbounds);assert all(n['fingerprint'] and not n['skip-cert-verify'] for n in clash['proxies'])
 providers=clash['rule-providers']
 assert providers['cn-domains']['behavior']=='domain' and providers['cn-ips']['behavior']=='ipcidr'
 assert clash['rules'][-3:]==['RULE-SET,cn-domains,DIRECT','RULE-SET,cn-ips,DIRECT,no-resolve','MATCH,PROXY']
 downloader=next(o for o in sbox['outbounds'] if o.get('domain_resolver')=='local' and o['type']=='direct')
 assert all(r['download_detour']==downloader['tag'] for r in sbox['route']['rule_set'])
 assert sbox['route']['rules'][-1]['rule_set']==[r['tag'] for r in sbox['route']['rule_set']]
 assert [x['tag'] for x in outbounds]==['AnyTLS 01 · ACME','节点·1']
 assert [x['name'] for x in clash['proxies']]==['AnyTLS 01 · ACME','节点·1']
 import base64,urllib.parse
 links=base64.b64decode(urllib.request.urlopen(url+'?format=base64').read()).decode().splitlines()
 with urllib.request.urlopen(urllib.request.Request(url,headers={'User-Agent':'unknown-test-client'})) as response:
  assert base64.b64decode(response.read(),validate=True).decode().splitlines()==links
  assert 'User-Agent' in response.headers['vary'] and 'attachment' in response.headers['content-disposition']
 assert [urllib.parse.unquote(urllib.parse.urlsplit(x).fragment) for x in links]==['AnyTLS 01 · ACME','节点·1']
 # Each dedicated client profile retains self-signed certificate verification.
 stash=sub(url+'?format=stash');assert all(n['server-cert-fingerprint'] and not n['skip-cert-verify'] for n in stash['proxies'])
 assert sub(url+'?format=clashmeta')==clash
 for fmt in ['surge','surfboard']:
  raw=urllib.request.urlopen(url+'?format='+fmt).read().decode()
  assert 'AnyTLS 01 · ACME = anytls,' in raw and '节点·1 = anytls,' in raw
  assert 'server-cert-fingerprint-sha256=' in raw and 'skip-cert-verify=false' in raw
  assert raw.startswith('#!MANAGED-CONFIG '+url+'?format='+fmt) and '[Proxy Group]' in raw and 'FALLBACK = fallback,' in raw
  assert 'external-controller' not in raw and 'allow-wifi-access = false' in raw
 passed('six client templates preserve per-user credentials and self-signed certificate pins; managed URLs remain valid')
 # Forwarding changes only the client endpoint. Older API clients may omit both relay fields.
 relay_node=node(servers[0],plans[0],'AnyTLS 01 · ACME')
 edit_path='/admin/nodes/'+str(nodes[0])
 admin.call(edit_path,'PUT',{**relay_node,'relay_enabled':True,'relay_port':443})
 admin.call(edit_path,'PUT',relay_node)
 assert next(x for x in admin.call('/admin/nodes')[0]['items'] if x['id']==nodes[0])['relay_port']==443
 assert next(x for x in sub(url+'?format=sing-box')['outbounds'] if x.get('tag')==relay_node['name'])['server_port']==443
 assert admin.call('/agent/config',headers=agents[0])[0]['nodes'][0]['port']==relay_node['port']
 for fields in ({'relay_enabled':True},{'relay_enabled':True,'relay_port':0},{'relay_enabled':False,'relay_port':443}):
  admin.call(edit_path,'PUT',{**relay_node,**fields},400)
 admin.call('/admin/nodes','POST',{**relay_node,'name':'Listener collision','relay_enabled':True,'relay_port':14443},400)
 admin.call(edit_path,'PUT',{**relay_node,'relay_enabled':False})
 assert next(x for x in sub(url+'?format=sing-box')['outbounds'] if x.get('tag')==relay_node['name'])['server_port']==relay_node['port']
 passed('direct and forwarded endpoints, legacy edits, origin listener collision and relay validation')
 # Internal groups may move, but a node label must never be renamed to hide a collision.
 sql(f"UPDATE nodes SET name='AUTO' WHERE id={nodes[1]}")
 dynamic=sub(url+'?format=sing-box');assert dynamic['outbounds'][0]['default']=='AUTO_'
 assert [x['tag'] for x in dynamic['outbounds'] if x['type']=='anytls']==['AnyTLS 01 · ACME','AUTO']
 dynamic=sub(url+'?format=clash');assert dynamic['proxy-groups'][1]['name']=='AUTO_'
 sql(f"UPDATE nodes SET name='AnyTLS 01 · ACME' WHERE id={nodes[1]}")
 sub(url+'?format=sing-box',400);sub(url+'?format=clash',400)
 sql(f"UPDATE nodes SET name='节点·1' WHERE id={nodes[1]}")
 passed('exact subscription labels, movable internal groups and explicit duplicate-name errors')

 core=os.environ.get('ASTRIVA_TEST_CORE')
 if core:
  config=root/'subscription.json';config.write_text(json.dumps(sbox));p=subprocess.run([core,'check','-c',str(config)],capture_output=True);assert p.returncode==0,p.stderr.decode()
 configs=[admin.call('/agent/config',headers=agents[i])[0] for i in range(2)];assert configs[0]['nodes'][0]['users'][0]['password']==configs[1]['nodes'][0]['users'][0]['password']==password
 assert configs[1]['nodes'][1]['users']==[]
 serialized=json.dumps(admin.call('/admin/nodes')[0]);assert '"private_key"' not in serialized and 'PRIVATE KEY' not in serialized
 assert sql("SELECT count(*) FROM proxy_credentials WHERE password NOT LIKE 'v1:%' OR token NOT LIKE 'v1:%'")=='0'
 assert sql("SELECT count(*) FROM nodes WHERE private_key<>'' AND private_key NOT LIKE 'v1:%'")=='0'
 passed('two servers share one per-user UUID; plan isolation, pinned self-signed subscriptions and encrypted secrets')
 def report(index,upload,download,runid=None):
  return admin.call('/agent/heartbeat','POST',dict(version='test',core_version='1.14.4',revision=configs[index]['revision'] if index<2 else '',running=True,error='',usage=[dict(run_id=runid or runs[index],grant_id=grant,upload=upload,download=download)]),headers=agents[index])
 runs=[str(uuid.uuid4()) for _ in servers]
 report(0,4096,8192);report(0,4096,8192);report(1,16384,32768);report(0,1,1)
 g=user.call('/subscription')[0]['grant'];assert (g['upload'],g['download'])==(20480,40960)
 admin.call('/agent/heartbeat','POST',dict(version='test',core_version='test',revision='',running=True,error='',usage=[dict(run_id=runs[2],grant_id=grant,upload=100,download=100)]),403,agents[2])
 passed('cross-server accounting, duplicate/reordered reports and unassigned-user rejection')
 sql(f"UPDATE grants SET expires_at=now()-interval '1 second' WHERE id={grant}");assert admin.call('/agent/config',headers=agents[0])[0]['nodes'][0]['users']==[];sub(url,403)
 sql(f"UPDATE grants SET expires_at=now()+interval '1 day' WHERE id={grant}");report(0,2*1024*1024,8192);assert user.call('/subscription')[0]['nodes']==[];assert admin.call('/agent/config',headers=agents[1])[0]['nodes'][0]['users']==[];sub(url,403)
 passed('expiry and combined quota exhaustion remove all authorization and reject subscription retrieval')
 next_grant=admin.call('/admin/grants','POST',dict(user_id=uid,plan_id=plans[1]))[0]['id'];assert next_grant!=grant
 account=user.call('/subscription')[0];assert account['url']==url and [n['id'] for n in account['nodes']]==[other];assert sub(url+'?format=sing-box')['outbounds'][1]['password']==password
 user.call('/subscription/rotate','POST',{});sub(url,404);newurl=user.call('/subscription')[0]['url'];assert newurl!=url;assert sub(newurl+'?format=sing-box')['outbounds'][1]['password']!=password
 desired=admin.call('/agent/config',headers=agents[1])[0];assert desired['nodes'][0]['users']==[];assert desired['nodes'][1]['users'][0]['grant_id']==next_grant
 passed('package replacement preserves credentials; explicit rotation changes every node credential and invalidates old URLs')
 admin.call('/admin/grants/'+str(next_grant),'DELETE');assert user.call('/subscription')[0]['nodes']==[];sub(newurl,403)
 passed('grant revocation is enforced independently of cached client subscriptions')
 replacement=renew(admin,servers[0])
 assert replacement['controller']==origin and replacement['data_dir']=='/var/lib/astriva-agent'
 admin.call('/agent/config',status=401,headers=agents[0]);admin.call('/agent/config',headers={'Authorization':'Bearer '+replacement['token']})
 admin.call('/admin/servers','POST',dict(name='duplicate',host='192.0.2.10',ssh_port=22,fingerprint='SHA256:'+'A'*43,enabled=True),422)
 passed('manual failover revokes old agent tokens and legacy SSH fields are rejected')
 print('Network test artifacts:',root)
finally:
 process=state['process']
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
