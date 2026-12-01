#!/usr/bin/env python3
"""Isolated component checks and durable batch dispatch; no SSH, real updates or GitHub."""
import pathlib,sys,os,json,uuid,time,hashlib,threading,socketserver,http.server,concurrent.futures,subprocess
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
release={'version':'v0.10.9','components':{'agent':'0.7.1','core':'1.14.4-yjunit.3','maintenance':'0.10.9','maintenance_api':1}}
calls=0
class Handler(http.server.BaseHTTPRequestHandler):
 def log_message(self,*args):pass
 def do_POST(self):
  global calls
  assert self.path=='/check-node';self.rfile.read(int(self.headers.get('Content-Length','0')));calls+=1
  raw=json.dumps(release).encode();self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(raw)));self.end_headers();self.wfile.write(raw)
class Server(socketserver.ThreadingMixIn,socketserver.UnixStreamServer):daemon_threads=True
sock=str(root/'maintenance.sock');mock=Server(sock,Handler);threading.Thread(target=mock.serve_forever,daemon=True).start();env['YJUNIT_MAINTENANCE_SOCKET']=sock
tokens={}
def node(name,agent='0.7.1',core='sing-box version 1.14.4-yjunit.3',updater='0.10.0',enabled=True,online=True,deploy='ready'):
 token=uuid.uuid4().hex+uuid.uuid4().hex
 sid=int(sql(f"INSERT INTO servers(name,host,ssh_port,fingerprint,token_hash,agent_version,core_version,updater_version,updater_arch,updater_seen,enabled,deploy_state) VALUES('{name}','192.0.2.1',{2200+len(tokens)},'fixture',decode('{hashlib.sha256(token.encode()).hexdigest()}','hex'),'{agent}','{core}','{updater}','amd64',now()-interval '{0 if online else 3600} seconds',{str(enabled).lower()},'{deploy}') RETURNING id").splitlines()[0]);tokens[sid]=token;sql(f"UPDATE servers SET updater_features='retirement-v1,node-repository-v1' WHERE id={sid}");return sid
def poll(sid):return a.call('/agent/update',headers={'Authorization':'Bearer '+tokens[sid],'X-YJunit-Updater-Version':'0.10.0','X-YJunit-Arch':'amd64','X-Yjunit-Features':'retirement-v1,node-repository-v1'})[0]['job']
def report(sid,job,status):return a.call('/agent/update/'+job,'POST',{'state':status,'message':'fixture '+status},headers={'Authorization':'Bearer '+tokens[sid]})
def check(sid):return a.call(f'/admin/servers/{sid}/update-check','POST',{})[0]
def clear():sql('DELETE FROM rate_limits')
def restart():
 global process
 process.terminate();process.wait(timeout=10);start()
try:
 start();a=Client();a.login(email,secret);u=Client();pw='Update-fixture-password-2026';u.call('/register','POST',{'email':'node-update@example.test','name':'Fixture','password':pw},201);u.login('node-update@example.test',pw)
 current=node('Current');old=node('Old','0.7.0');offline=node('Offline','0.7.0',online=False);disabled=node('Disabled','0.7.0',enabled=False);unknown=node('Unknown','');newer=node('Newer','0.8.0');installing=node('Installing','0.7.0',deploy='installing');prefix=node('Core prefix','0.7.1','sing-box version 1.14.4-yjunit.30');busy=node('Busy','0.7.0')
 sql("UPDATE servers SET updater_features='retirement-v1,node-repository-v1'")
 sql(f"INSERT INTO server_updates(id,server_id,version,state,actor_id) VALUES('{uuid.uuid4()}',{busy},'v0.10.8','pending',1)")
 sql(f"UPDATE servers SET updater_features='' WHERE id={current}");assert check(current)['status']=='migration_required';sql(f"UPDATE servers SET updater_features='retirement-v1,node-repository-v1' WHERE id={current}")
 assert check(current)['available'] is False
 # Increasing only the panel/updater release never requests a node update.
 release['version']='v99.0.0';release['components']['maintenance']='99.0.0';assert check(current)['status']=='latest'
 clear()
 for sid,status in [(old,'available'),(offline,'offline'),(disabled,'disabled'),(unknown,'unknown'),(newer,'newer'),(installing,'installing'),(prefix,'newer'),(busy,'active')]:assert check(sid)['status']==status
 clear();release['components']['core']='1.14.4-yjunit.10';assert check(current)['available'] and not check(prefix)['available'];release['components']['core']='1.14.4-yjunit.3'
 release['components']['core']='invalid';a.call(f'/admin/servers/{current}/update-check','POST',{},400);release['components']['core']='1.14.4-yjunit.3'
 u.call(f'/admin/servers/{old}/update-check','POST',{},403)
 passed('panel-only version changes do not trigger node updates; exact core revision order, malformed manifests and eligibility states are enforced')
 clear();release['components']['xray']='26.10.29-yjunit.1'
 assert check(current)['status']=='available'
 sql(f"UPDATE servers SET xray_version='Xray 26.10.29-yjunit.1 (Xray) Custom' WHERE id={current}")
 assert check(current)['status']=='latest'
 release['components']['xray']='26.10.29-yjunit.2';assert check(current)['status']=='available'
 release['components']['xray']='26.10.28-yjunit.1';assert check(current)['status']=='newer'
 release['components']['xray']='invalid';a.call(f'/admin/servers/{current}/update-check','POST',{},400)
 del release['components']['xray'];clear()
 passed('Xray missing component, exact patch versions, independent update and downgrade rejection')

 clear();batch={'password':secret,'idempotency':str(uuid.uuid4())};before=calls
 u.call('/admin/server-updates/batch','POST',batch,403);a.call('/admin/server-updates/batch','POST',batch|{'password':'wrong'},400)
 assert calls==before and sql('SELECT count(*) FROM server_update_batches')=='0'
 a.call(f'/admin/servers/{current}/update','POST',{'password':secret,'version':'v99.0.0'},400)
 a.call(f'/admin/servers/{old}/update','POST',{'password':secret,'version':'v0.1.0'},400)
 clear()
 # 1000 additional eligible servers exercise a single manifest fetch and bounded response pages.
 sql("INSERT INTO servers(name,host,ssh_port,fingerprint,token_hash,agent_version,core_version,updater_version,updater_arch,updater_seen) SELECT 'Scale-'||n,'192.0.2.2',2200+n,'fixture',decode(md5('isolated-scale-'||n),'hex'),'0.7.0','sing-box version 1.14.4-yjunit.3','0.10.0','amd64',now() FROM generate_series(1,1000) n")
 sql("UPDATE servers SET updater_features='retirement-v1,node-repository-v1'")
 before=calls;at=time.monotonic();bid=a.call('/admin/server-updates/batch','POST',batch)[0]['id'];elapsed=time.monotonic()-at
 assert calls==before+1
 r=a.call('/admin/server-updates/batch?id='+bid)[0];assert r['summary']=={'total':1009,'skipped':8,'pending':1001,'running':0,'succeeded':0,'failed':0},r['summary']
 assert len(r['items'])==20
 assert len(a.call('/admin/server-updates/batch?id='+bid+'&page_size=500&page=2')[0]['items'])==500
 assert len(a.call('/admin/server-updates/batch?id='+bid+'&page_size=500&page=3')[0]['items'])==9
 assert 'password' not in json.dumps(r) and secret not in json.dumps(r)
 a.call('/admin/server-updates/batch','POST',batch);assert calls==before+1
 assert sql(f"SELECT count(*) FROM server_updates WHERE batch_id='{bid}'")=='1001'
 u.call('/admin/server-updates/batch',status=403)
 passed(f'password-first batch admission, one manifest request for 1009 servers ({elapsed:.2f}s), persisted skip reasons and 20/500 row pagination')
 # Two independently submitted batches cannot enqueue the same server twice.
 clear()
 with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
  ids=[x[0]['id'] for x in pool.map(lambda _:a.call('/admin/server-updates/batch','POST',{'password':secret,'idempotency':str(uuid.uuid4())}),range(2))]
 assert all(a.call('/admin/server-updates/batch?id='+x)[0]['summary']['skipped']==1009 for x in ids)
 assert sql(f"SELECT count(*) FROM server_updates WHERE batch_id='{bid}'")=='1001'
 # Capture 8 of the synthetic agents into usable, unique authorization tokens.
 ids=[int(x) for x in sql("SELECT id FROM servers WHERE name LIKE 'Scale-%' ORDER BY id LIMIT 8").splitlines()]
 for sid in ids:
  token=uuid.uuid4().hex+uuid.uuid4().hex;tokens[sid]=token;sql(f"UPDATE servers SET token_hash=decode('{hashlib.sha256(token.encode()).hexdigest()}','hex') WHERE id={sid}")
 with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:jobs=list(pool.map(poll,ids))
 active=[(sid,j) for sid,j in zip(ids,jobs) if j];assert len(active)==3
 assert sql(f"SELECT count(*) FROM server_updates WHERE batch_id='{bid}' AND state='running'")=='3'
 for sid,j in active:assert poll(sid)['id']==j['id']
 queued=next(sid for sid,j in zip(ids,jobs) if j is None)
 report(active[0][0],active[0][1]['id'],'succeeded');assert poll(queued) is not None
 report(active[1][0],active[1][1]['id'],'failed');assert a.call('/admin/server-updates/batch?id='+bid)[0]['summary']['failed']==1
 # A different server cannot report another server's job.
 a.call('/agent/update/'+active[2][1]['id'],'POST',{'state':'succeeded','message':'invalid'},404,headers={'Authorization':'Bearer '+tokens[queued]})
 restart();assert a.call('/admin/server-updates/batch?id='+bid)[0]['summary']['succeeded']==1
 assert poll(active[2][0])['id']==active[2][1]['id']
 passed('overlapping batches do not duplicate jobs; concurrent agent claims cap at three, results release slots, forged reports fail and restart preserves progress')
 clear();single=node('Single-old','0.7.0')
 job=a.call(f'/admin/servers/{single}/update','POST',{'password':secret,'version':'v99.0.0'})[0]['id']
 assert poll(single)['id']==job
 report(single,job,'running');report(single,job,'succeeded')
 sql(f"UPDATE servers SET agent_version='0.7.1' WHERE id={single}")
 a.call(f'/admin/servers/{single}/update','POST',{'password':secret,'version':'v99.0.0'},400)
 passed('individual eligible updates retain the existing agent polling/reporting protocol')
 if os.environ.get('YJUNIT_UPDATE_BROWSER'):
  clear();f=root/'node-update-browser.json';f.write_text(json.dumps({'origin':origin,'email':email,'password':secret,'current_id':current,'old_id':old,'output':str(root)}));f.chmod(0o600)
  subprocess.run(['node',str(pathlib.Path(__file__).with_name('server-updates-browser.mjs')),str(f)],check=True)
 print('Node update checks:',len(checks),'Artifacts:',root,flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close();mock.shutdown();mock.server_close()
