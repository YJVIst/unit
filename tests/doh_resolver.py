#!/usr/bin/env python3
"""Targeted local resolver integration: real PostgreSQL, wire DNS and fixed loopback upstream."""
from pathlib import Path
source=Path(__file__).with_name('builtin_doh.py').read_text()
exec(compile(source[:source.index('\ntry:\n start();')],str(Path(__file__).with_name('builtin_doh.py')),'exec'))
import struct,base64,ipaddress,statistics
public_state={'names':[],'mode':'normal'}
def wire(name='hk01.nodes.example.test',typ=1,opcode=0):return struct.pack('!HHHHHH',1234,0x100|(opcode<<11),1,0,0,0)+b''.join(bytes([len(x)])+x.encode() for x in name.split('.'))+b'\0'+struct.pack('!HH',typ,1)
class Public(http.server.BaseHTTPRequestHandler):
 def log_message(self,*a):pass
 def do_POST(self):
  q=self.rfile.read(int(self.headers['Content-Length']));public_state['names'].append(q)
  if public_state['mode']=='slow':time.sleep(1)
  if public_state['mode']=='fail':self.send_response(503);self.end_headers();return
  answer=q[:2]+struct.pack('!HHHHH',0x8180,1,1,0,0)+q[12:]+b'\xc0\x0c'+struct.pack('!HHIH',1,1,60,4)+ipaddress.ip_address('1.1.1.1').packed
  if public_state['mode']=='mismatch':answer=b'\xff\xff'+answer[2:]
  self.send_response(200);self.send_header('Content-Type','application/dns-message');self.end_headers();self.wfile.write(answer)
upstream=http.server.ThreadingHTTPServer(('127.0.0.1',19987),Public);threading.Thread(target=upstream.serve_forever,daemon=True).start();env['ASTRIVA_DOH_UPSTREAM_TEST_URL']='http://127.0.0.1:19987/dns-query'
def query(token,name='hk01.nodes.example.test',typ=1,method='POST',expected=200,raw=None,ctype='application/dns-message'):
 data=wire(name,typ) if raw is None else raw
 url=origin+'/dns-query/'+token
 if method=='GET':url+='?dns='+base64.urlsafe_b64encode(data).decode().rstrip('=')
 req=urllib.request.Request(url,data=data if method=='POST' else None,method=method,headers={'Content-Type':ctype,'User-Agent':''})
 try:r=urllib.request.urlopen(req,timeout=8)
 except urllib.error.HTTPError as e:r=e
 body=r.read();assert r.status==expected,(r.status,expected,body[:150]);assert r.headers.get('Cache-Control')=='no-store'
 if expected!=200:return body
 assert r.headers.get('Content-Type')=='application/dns-message';return {'rcode':body[3]&15,'answers':struct.unpack('!H',body[6:8])[0],'body':body}
def status(c):return c.call('/subscription')[0]['private_doh']
def token(c):return status(c)['url'].rsplit('/',1)[1]
def scope(all_plans,ids):return a.call('/admin/doh/service','PUT',{'all_plans':all_plans,'plan_ids':ids,'version':cfg()['version']})[0]
def fixture_ready():sql("UPDATE builtin_doh_settings SET resolver_ready=true")
try:
 start();a=Client();a.login(email,secret);u=Client();v=Client();pw='Resolver-fixture-password-2026'
 uid=u.call('/register','POST',{'email':'resolver@example.test','name':'resolver','password':pw},201)[0]['user']['id'];u.login('resolver@example.test',pw)
 vid=v.call('/register','POST',{'email':'other@example.test','name':'other','password':pw},201)[0]['user']['id'];v.login('other@example.test',pw)
 for endpoint in ['/admin/doh/service','/admin/doh/zones','/admin/doh/records']:
  Client().call(endpoint,status=401);u.call(endpoint,status=403)
 a.call('/admin/private-doh',status=404);a.call('/admin/private-doh/retry','POST',{},405)
 a.call('/admin/doh/zones','POST',{'name':'nodes.example.test','enabled':True},403,{'X-CSRF-Token':'wrong'})
 toggle(True);save();a.call('/admin/doh/activate','POST',{'version':cfg()['version']},400);assert not cfg()['resolver_ready']
 passed('admin isolation, CSRF, removed external endpoints and HTTPS activation gate')
 for name in ['https://x.test',"x';drop.table",'127.0.0.1','*.example.test','zone1.example.test']:
  a.call('/admin/doh/zones','POST',{'name':name,'enabled':True},400)
 zid=a.call('/admin/doh/zones','POST',{'name':'nodes.example.test','enabled':True})[0]['id'];a.call('/admin/doh/zones','POST',{'name':'nodes.example.test','enabled':True},400)
 rec={'zone_id':zid,'name':'hk01.nodes.example.test','record_type':'A','value':'203.0.113.10','ttl':60,'enabled':True}
 rid=a.call('/admin/doh/records','POST',rec)[0]['id']
 a.call('/admin/doh/records','POST',rec,400)
 for patch in [{'name':'nodes.example.test.attacker.test'},{'value':"';DROP TABLE users;--"},{'record_type':'CNAME'},{'ttl':1},{'record_type':'AAAA'},{'name':'*.nodes.example.test'}]:a.call('/admin/doh/records','POST',{**rec,**patch},400)
 a.call('/admin/doh/records','POST',{**rec,'record_type':'AAAA','value':'2001:db8::10'})
 a.call('/admin/doh/records','POST',{**rec,'name':'secret.nodes.example.test','value':'192.0.2.99'})
 passed('private record CRUD validates domains, SQL-injection input, address families, TTL and duplicates')
 sql("INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit,prices) VALUES(100,'DoH plan',30,1000000,2,'{\"monthly\":1000}'),(101,'Other plan',30,1000000,2,'{}'); INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES(100,'fixture','192.0.2.1',22,'fixture',decode('"+hashlib.sha256(b'a'*64).hexdigest()+"','hex')); INSERT INTO nodes(id,server_id,name,address,port,sni,cert_mode,cert_domain) VALUES(1000,100,'DoH AnyTLS','hk01.nodes.example.test',20443,'node.example.test','acme','node.example.test'),(1001,100,'Secret','secret.nodes.example.test',20444,'node.example.test','acme','node.example.test'); INSERT INTO node_plans VALUES(1000,100),(1001,101)")
 sql("UPDATE servers SET agent_version='0.10.4',core_version='1.14.4-yjunit.5' WHERE id=100")
 a.call('/admin/nodes','POST',dict(protocol='vless',protocol_options={},name='DoH VLESS',server_id=100,address='hk01.nodes.example.test',port=20445,enabled=True,plan_ids=[100],multiplier=1,cert_mode='self_signed',cert_domain='node.example.test',sni='node.example.test',insecure=False))
 a.call('/admin/grants','POST',{'user_id':uid,'plan_id':100});a.call('/admin/grants','POST',{'user_id':vid,'plan_id':101})
 assert status(u)['status']=='pending';fixture_ready()
 end=time.monotonic()+12
 while time.monotonic()<end and sql('SELECT count(*) FROM builtin_doh_users')!='2':time.sleep(.2)
 assert sql('SELECT count(*) FROM builtin_doh_users')=='2'
 tu=token(u);tv=token(v);assert tu!=tv and len(tu)==64
 subscription=u.call('/subscription')[0]['url'];assert tu not in subscription
 assert sql(f"SELECT token FROM builtin_doh_users WHERE user_id={uid}").startswith('v1:')
 passed('valid users receive independent encrypted local tokens automatically; subscription token is separate')
 for method in ['GET','POST']:
  r=query(tu,method=method);assert r['rcode']==0 and r['answers']==1 and ipaddress.ip_address('203.0.113.10').packed in r['body']
  r=query(tu,typ=28,method=method);assert r['rcode']==0 and r['answers']==1 and ipaddress.ip_address('2001:db8::10').packed in r['body']
 assert query(tu,typ=16)['rcode']==0 and query(tu,typ=16)['answers']==0
 assert query(tu,typ=255)['rcode']==5
 assert query(tu,'secret.nodes.example.test')['rcode']==3
 assert query(tv)['rcode']==3
 assert query(tu,'missing.nodes.example.test')['rcode']==3
 assert not public_state['names'];query('0'*64,expected=403)
 query(tu,raw=b'bad',expected=400);query(tu,ctype='application/json',expected=415);query(tu,raw=b'x'*4097,expected=413)
 assert query(tu,raw=wire(opcode=5))['rcode']==4
 passed('real GET/POST A and AAAA, NODATA/NXDOMAIN, package isolation, empty UA and malformed requests')
 assert query(tu,'example.com')['answers']==1 and len(public_state['names'])==1
 public_state['mode']='slow'
 with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
  slow=[pool.submit(query,tu,'example.com') for _ in range(4)];time.sleep(.15)
  at=time.monotonic();assert query(tu)['rcode']==0;assert time.monotonic()-at<.5
  for future in slow:assert future.result()['rcode']==0
 public_state['mode']='mismatch';assert query(tu,'example.org')['rcode']==2
 public_state['mode']='fail';assert query(tu,'example.net')['rcode']==2;public_state['mode']='normal'
 z=a.call('/admin/doh/zones')[0]['items'][0];a.call('/admin/doh/zones/'+str(zid),'PUT',{'enabled':False,'version':z['version']});n=len(public_state['names']);assert query(tu)['rcode']==3 and len(public_state['names'])==n
 a.call('/admin/doh/zones/'+str(zid),'PUT',{'enabled':True,'version':z['version']+1})
 a.call('/admin/doh/records/'+str(rid),'PUT',{**rec,'value':'203.0.113.11','version':1});assert ipaddress.ip_address('203.0.113.11').packed in query(tu)['body']
 a.call('/admin/doh/records/'+str(rid),'PUT',{**rec,'version':1},409)
 passed('private names never reach public upstream; upstream mismatches fail closed; record changes take effect')
 for sql_change,sql_restore in [(f'UPDATE users SET enabled=false WHERE id={uid}',f'UPDATE users SET enabled=true WHERE id={uid}'),(f'UPDATE grants SET expires_at=now()-interval \'1 day\' WHERE user_id={uid}',f'UPDATE grants SET expires_at=now()+interval \'30 days\' WHERE user_id={uid}'),(f'UPDATE grants SET upload=quota_bytes WHERE user_id={uid}',f'UPDATE grants SET upload=0 WHERE user_id={uid}'),('UPDATE plans SET enabled=false WHERE id=100','UPDATE plans SET enabled=true WHERE id=100'),(f'UPDATE grants SET enabled=false WHERE user_id={uid}',f'UPDATE grants SET enabled=true WHERE user_id={uid}')]:
  sql(sql_change);query(tu,expected=403);sql(sql_restore);assert query(tu)['rcode']==0
 sql(f"UPDATE grants SET one_time=true,expires_at='9999-12-31T00:00:00Z' WHERE user_id={uid}");assert query(tu)['rcode']==0
 sql(f"UPDATE grants SET one_time=false,expires_at=now()+interval '30 days' WHERE user_id={uid}")
 scope(False,[101]);query(tu,expected=403);assert status(u)['enabled']==False;scope(False,[]);query(tv,expected=403);scope(True,[])
 passed('immediate revocation for expiry, quota, disabled user/plan/grant and scope changes; one-time plans remain valid')
 u.call('/subscription/rotate','POST',{});query(tu,expected=403);new=token(u);assert new!=tu;tu=new;assert query(tu)['rcode']==0
 toggle(False);query(tu,expected=403);toggle(True);assert query(tu)['rcode']==0
 # Render each supported complete subscription, preserving a unique per-user DoH URL.
 url=u.call('/subscription')[0]['url'];doh=status(u)['url']
 for fmt in ['clashmeta','stash','sing-box','xray','surge','surfboard']:
  r=u.op.open(url+'?format='+fmt);body=r.read().decode();assert tu in body,(fmt,body[:100])
 r=u.op.open(url+'?format=base64');assert tu not in r.read().decode()
 passed('subscription reset rotates local DoH token; six complete templates carry it; Base64 remains node-only')
 # Provider writes contain only the public resolver endpoint, never private node names/addresses.
 reset();state['dns']=[{'id':'a'*32,'comment':'unrelated'}];a.call('/admin/doh/dns','POST',{'address':'8.8.8.8','version':cfg()['version']},400);assert state['writes']==0
 state['dns']=[];a.call('/admin/doh/dns','POST',{'address':'8.8.8.8','version':cfg()['version']});assert state['writes']==1 and state['dns'][0]['name']=='doh.zone1.example.test';assert not cfg()['resolver_ready']
 a.call('/admin/doh/dns','POST',{'address':'8.8.4.4','version':cfg()['version']});assert state['writes']==2 and state['dns'][0]['content']=='8.8.4.4'
 a.call('/admin/doh/dns','POST',{'address':'127.0.0.1','version':cfg()['version']},400);fixture_ready()
 passed('Cloudflare owned-record creation/update, collision protection, public-IP validation and activation reset')
 time.sleep(1.1)
 def request_once(_):
  at=time.monotonic();assert query(tu)['rcode']==0;return (time.monotonic()-at)*1000
 with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:timings=list(pool.map(request_once,range(80)))
 (root/'resolver-load.json').write_text(json.dumps({'queries':80,'concurrency':8,'p50_ms':statistics.median(timings),'p95_ms':sorted(timings)[75],'max_ms':max(timings)}))
 passed('80 real DNS requests at concurrency 8 returned correct answers without dropped or mixed responses')
 process.terminate();process.wait(timeout=10);start();assert token(u)==tu;assert query(tu)['rcode']==0
 assert sql('SELECT count(*) FROM private_doh_users')=='0'
 assert 'private_doh_enqueue' not in sql("SELECT pg_get_functiondef('private_doh_plan_event'::regproc)")
 assert tu not in (root/'server.log').read_text()
 passed('local token persistence across restart and no legacy reconciliation jobs')
 if os.environ.get('ASTRIVA_DOH_BROWSER')=='1':
  config=root/'resolver-browser.json';config.write_text(json.dumps({'origin':origin,'email':email,'password':secret,'output':str(root)}));config.chmod(0o600);subprocess.run(['node',str(Path(__file__).with_name('doh-resolver-browser.mjs')),str(config)],check=True)
 print('ALL',len(checks),'LOCAL DOH RESOLVER GROUPS PASSED');print('Artifacts:',root)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 server.shutdown();server.server_close();upstream.shutdown();upstream.server_close();log.close()
