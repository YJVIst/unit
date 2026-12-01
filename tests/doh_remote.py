#!/usr/bin/env python3
"""Multi-server DoH integration, isolated *_test PostgreSQL and fake Cloudflare only."""
from pathlib import Path
source=Path(__file__).with_name('doh_resolver.py').read_text()
exec(compile(source[:source.index('\ntry:\n start();')],str(Path(__file__).with_name('doh_resolver.py')),'exec'))
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
env['ASTRIVA_DB_CONNECTIONS']='2'
import uuid
old_get=CF.do_GET
state['dns']=[]
def cf_get(self):
 if '/dns_records' not in self.path:return old_get(self)
 name=urllib.parse.parse_qs(urllib.parse.urlsplit(self.path).query).get('name',[''])[0]
 data=[v for v in state['dns'] if v['name']==name]
 self.send_response(200);self.send_header('Content-Type','application/json');self.end_headers();self.wfile.write(json.dumps({'success':True,'result':data}).encode())
def cf_write(self):
 assert self.headers.get('Authorization')=='Bearer '+KEY
 body=json.loads(self.rfile.read(int(self.headers.get('Content-Length',0))) or '{}');state['writes']+=1
 if self.path.endswith('/batch'):
  for d in body.get('deletes',[]):state['dns']=[v for v in state['dns'] if v['id']!=d['id']]
  for v in body.get('puts',[]):state['dns']=[v if old['id']==v['id'] else old for old in state['dns']]
  for v in body.get('posts',[]):state['dns'].append({**v,'id':uuid.uuid4().hex})
  result={}
 else:
  result={**body,'id':uuid.uuid4().hex};state['dns'].append(result)
 self.send_response(200);self.send_header('Content-Type','application/json');self.end_headers();self.wfile.write(json.dumps({'success':True,'result':result}).encode())
CF.do_GET=cf_get;CF.do_POST=CF.do_PUT=CF.do_PATCH=cf_write

def seal(v):
 nonce=os.urandom(12);return 'v1:'+nonce.hex()+':'+AESGCM(bytes.fromhex(env['ASTRIVA_DATA_KEY'])).encrypt(nonce,v.encode(),None).hex()
def deployment():return a.call('/admin/doh/deployment')[0]
def sync(letter='a',revision='',expected=200):
 value,headers=Client().call('/agent/doh/sync','POST',{'revision':revision,'applied_revision':revision,'error':'','queued_batches':0},expected,{'Authorization':'Bearer '+letter*64})
 if value.get('assigned'):assert headers['X-Accel-Buffering']=='no'
 return value
def prep(ids,local=False,address=''):
 out=a.call('/admin/doh/deployment','PUT',{'version':deployment()['deployment']['version'],'server_ids':ids,'include_local':local,'local_address':address})[0]
 sql('UPDATE doh_deployment SET pending=false') # Control background activation explicitly in this fixture.
 return out
try:
 start();a=Client();a.login(email,secret);u=Client();pw='Multi-DoH-fixture-password-2026'
 uid=u.call('/register','POST',{'email':'remote@example.test','name':'remote','password':pw},201)[0]['user']['id'];u.login('remote@example.test',pw)
 for c,expected_status in [(Client(),401),(u,403)]:c.call('/admin/doh/deployment',status=expected_status)
 Client().call('/agent/doh/sync','POST',{'revision':'','applied_revision':'','error':'','queued_batches':0},401)
 toggle(True);save();fixture_ready()
 for sid,letter,ip in [(100,'a','8.8.8.8'),(101,'b','8.8.4.4'),(102,'c','9.9.9.9')]:
  sql(f"INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash,last_seen,doh_capable) VALUES({sid},'fixture{sid}','{ip}',22,'fixture',decode('{hashlib.sha256((letter*64).encode()).hexdigest()}','hex'),now(),true)")
 sql("INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit,prices) VALUES(100,'Remote plan',30,1000000,2,'{}'); INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain) VALUES(1000,100,'fixture','hk01.nodes.example.test',20443,'node.example.test','acme','node.example.test'); INSERT INTO node_plans VALUES(1000,100)")
 a.call('/admin/grants','POST',{'user_id':uid,'plan_id':100});t=token(u);hashed=hashlib.sha256(t.encode()).hexdigest()
 z=a.call('/admin/doh/zones','POST',{'name':'nodes.example.test','enabled':True})[0]['id'];a.call('/admin/doh/records','POST',{'zone_id':z,'name':'hk01.nodes.example.test','record_type':'A','value':'203.0.113.10','ttl':60,'enabled':True})
 a.call('/admin/doh/deployment','PUT',{'version':1,'server_ids':[],'include_local':False},400)
 a.call('/admin/doh/deployment','PUT',{'version':1,'server_ids':[100],'include_local':False},403,{'X-CSRF-Token':'wrong'})
 out=prep([100,101]);assert {v['id'] for v in out['servers'] if v['selected']}=={100,101};assert not out['deployment']['include_local']
 assert not sync('c')['assigned'];assert 'private_key' not in json.dumps(out)
 cert=root/'cert.pem';key=root/'key.pem';subprocess.run(['openssl','req','-x509','-newkey','ec','-pkeyopt','ec_paramgen_curve:P-256','-nodes','-days','40','-subj','/CN=doh.zone1.example.test','-addext','subjectAltName=DNS:doh.zone1.example.test','-keyout',str(key),'-out',str(cert)],check=True,capture_output=True)
 sql("UPDATE doh_deployment SET certificate='"+seal(cert.read_text())+"',private_key='"+seal(key.read_text())+"',cert_domain=domain,cert_expires_at=now()+interval '40 days',version=version+1,pending=false")
 first=sync();second=sync('b');snap=first['snapshot'];assert first['revision']==second['revision'];assert hashed in snap['users'];assert sync('a',first['revision'])['snapshot'] is None
 assert t not in json.dumps(snap) and KEY not in json.dumps(snap) and env['DATABASE_URL'] not in json.dumps(snap)
 assert sql('SELECT count(*) FROM doh_remote_assignments WHERE retired_at IS NULL')=='2'
 assert all(Client().call('/agent/config',headers={'Authorization':'Bearer '+v*64})[0]['doh_server'] for v in ['a','b'])
 passed('multi-target selection, empty-selection/CSRF rejection, independent agent identities and shared hashed snapshots')
 for change,restore in [(f'UPDATE users SET subscription_frozen=true WHERE id={uid}',f'UPDATE users SET subscription_frozen=false WHERE id={uid}'),(f'UPDATE grants SET upload=quota_bytes WHERE user_id={uid}',f'UPDATE grants SET upload=0 WHERE user_id={uid}'),(f"UPDATE grants SET expires_at=now()-interval '1 day' WHERE user_id={uid}",f"UPDATE grants SET expires_at=now()+interval '30 days' WHERE user_id={uid}")]:
  sql(change);assert all(hashed not in sync(v)['snapshot']['users'] for v in ['a','b']);sql(restore);assert all(hashed in sync(v)['snapshot']['users'] for v in ['a','b'])
 u.call('/subscription/rotate','POST',{});new=token(u);assert t!=new;assert all(hashed not in sync(v)['snapshot']['users'] for v in ['a','b']);hashed=hashlib.sha256(new.encode()).hexdigest()
 passed('freeze, restore, exhausted quota, expiry and reset revoke credentials on every server')
 a.call('/admin/servers/100?force=true','DELETE',status=400);a.call('/admin/servers/101/failover','POST',{},400)
 a.call('/admin/doh/dns','POST',{'version':cfg()['version'],'address':'1.1.1.1'},400)
 # Both servers can drain their own batches; a third server cannot impersonate their assignment.
 now=int(time.time());record={'bucket':now//60*60,'key':'a'*64,'user_id':uid,'user_name':'remote','email':'remote@example.test','generation':hashed,'client_ip':'203.0.113.44','client_net':'203.0.113.0/24','user_agent':'fixture','qname':'hk01.nodes.example.test','qtype':'A','outcome':'success','blocked_by':'','hits':3,'last_seen':now}
 payload={'epoch':snap['epoch'],'batch':{'id':str(uuid.uuid4()),'logs':[record],'metrics':[]}}
 for _ in range(2):Client().call('/agent/doh/logs','POST',payload,headers={'Authorization':'Bearer '+'a'*64})
 assert sql("SELECT hits FROM doh_access_logs WHERE key=decode('"+'a'*64+"','hex')")=='3'
 Client().call('/agent/doh/logs','POST',payload,401,{'Authorization':'Bearer '+'c'*64})
 payload['batch']['id']=str(uuid.uuid4());Client().call('/agent/doh/logs','POST',payload,headers={'Authorization':'Bearer '+'b'*64});assert sql("SELECT hits FROM doh_access_logs WHERE key=decode('"+'a'*64+"','hex')")=='6'
 payload['batch']['logs'][0]['key']="';DROP TABLE users;--";Client().call('/agent/doh/logs','POST',payload,400,{'Authorization':'Bearer '+'b'*64})
 passed('assigned server guards, per-server log scope, replay deduplication and injection-shaped input rejection')
 # Exercise the exact DNS reconciler through its durable rollback job, without real TLS/network DNS changes.
 marker='YJunit DoH '+sql('SELECT instance_id FROM builtin_doh_settings');name='doh.zone1.example.test'
 state['dns']=[{'id':'e'*32,'name':name,'content':'1.1.1.1','type':'A','comment':marker,'proxied':True}]
 def reconcile(addresses):
  sql("UPDATE doh_deployment SET switching=true,pending=false,rollback_records='"+json.dumps(addresses)+"',next_retry=NULL")
  until=time.monotonic()+18
  while time.monotonic()<until and deployment()['deployment']['switching']:time.sleep(.25)
  assert not deployment()['deployment']['switching'];sql('UPDATE doh_deployment SET pending=false')
 reconcile([{'ip':'8.8.8.8','proxied':False},{'ip':'8.8.4.4','proxied':False}]);assert {v['content'] for v in state['dns']}=={'8.8.8.8','8.8.4.4'} and all(v['proxied'] is False for v in state['dns'])
 assert all(v['comment'].startswith('Astriva DoH ') for v in state['dns'])
 reconcile([{'ip':'8.8.4.4','proxied':True}]);assert len(state['dns'])==1 and state['dns'][0]['proxied'] is True
 reconcile([{'ip':'8.8.4.4','proxied':False}]);assert len(state['dns'])==1 and state['dns'][0]['proxied'] is False
 passed('Cloudflare batch replaces local IP with only selected remote IPs, removes stale records and respects both proxy states')
 # Proxy changes are allowed without removing targets and automatically queue reconciliation.
 save(proxied=True);assert deployment()['deployment']['pending'];sql('UPDATE doh_deployment SET pending=false');assert sync()['snapshot']['proxied'] is True
 save(proxied=False);sql('UPDATE doh_deployment SET pending=false');assert sync()['snapshot']['proxied'] is False
 sql('UPDATE servers SET last_seen=now() WHERE id IN (100,101)');prep([101]);assert not sync('a')['assigned'] and sync('b')['assigned']
 assert sql('SELECT count(*) FROM doh_remote_assignments WHERE retired_at IS NULL')=='1'
 passed('proxy setting updates all snapshots; deselecting an unpublished candidate revokes its role')
 print('ALL',len(checks),'MULTI DOH GROUPS PASSED',flush=True);print('Artifacts:',root,flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 server.shutdown();server.server_close();upstream.shutdown();upstream.server_close();log.close()
