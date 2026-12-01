#!/usr/bin/env python3
"""Targeted combined provider/service UI regression; isolated test PostgreSQL only."""
from pathlib import Path
source=Path(__file__).with_name('builtin_doh.py').read_text()
exec(compile(source[:source.index('\ntry:\n start();')],str(Path(__file__).with_name('builtin_doh.py')),'exec'))
try:
 start();a=Client();a.login(email,secret);toggle(True);save()
 sql("INSERT INTO plans(id,name,duration_days,traffic_bytes,device_limit,prices) VALUES(100,'DoH plan',30,1000000,2,'{}')")
 # Empty-zone deletion is authenticated, versioned, and cannot cascade records.
 z=a.call('/admin/doh/zones','POST',{'name':'delete.example.test','enabled':True})[0]['id']
 path='/admin/doh/zones/'+str(z)
 Client().call(path,'DELETE',{'version':1},401)
 member=Client();member.call('/register','POST',{'email':'zone-member@example.test','name':'member','password':'Zone-member-password-2026'},201);member.login('zone-member@example.test','Zone-member-password-2026')
 member.call(path,'DELETE',{'version':1},403)
 a.call(path,'DELETE',{'version':1},403,{'X-CSRF-Token':'invalid'})
 a.call(path,'DELETE',{'version':0},409)
 rid=a.call('/admin/doh/records','POST',{'zone_id':z,'name':'host.delete.example.test','record_type':'A','value':'203.0.113.4','ttl':60,'enabled':False,'version':0})[0]['id']
 a.call(path,'DELETE',{'version':1},400)
 assert sql('SELECT count(*) FROM builtin_doh_records WHERE id='+str(rid))=='1'
 a.call('/admin/doh/records/'+str(rid),'DELETE')
 a.call(path,'PUT',{'enabled':False,'version':1})
 a.call(path,'DELETE',{'version':1},409)
 a.call(path,'DELETE',{'version':2})
 assert sql('SELECT count(*) FROM builtin_doh_zones WHERE id='+str(z))=='0'
 a.call(path,'DELETE',{'version':2},404)
 print('PASS zone deletion authentication, CSRF, stale versions, disabled-record protection and empty-zone deletion',flush=True)
 # Race creation against deletion: neither path may silently remove a new record.
 import threading
 for attempt in range(4):
  zid=a.call('/admin/doh/zones','POST',{'name':f'race{attempt}.example.test','enabled':True})[0]['id'];barrier=threading.Barrier(2)
  def racing(path,method,body):
   barrier.wait()
   req=urllib.request.Request(origin+'/api'+path,method=method,data=json.dumps(body).encode(),headers={'Content-Type':'application/json','Origin':origin,'X-Requested-With':'Astriva','X-CSRF-Token':a.csrf})
   try:res=a.op.open(req,timeout=15)
   except urllib.error.HTTPError as e:res=e
   return res.status,json.load(res)
  with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
   create=pool.submit(racing,'/admin/doh/records','POST',{'zone_id':zid,'name':f'h.race{attempt}.example.test','record_type':'A','value':'203.0.113.8','ttl':60,'enabled':True,'version':0})
   remove=pool.submit(racing,'/admin/doh/zones/'+str(zid),'DELETE',{'version':1})
   cs,cr=create.result();ds,_=remove.result()
  assert (cs,ds) in [(200,400),(404,200)],(cs,ds)
  if cs==200:
   assert sql('SELECT count(*) FROM builtin_doh_records WHERE id='+str(cr['id']))=='1'
   a.call('/admin/doh/records/'+str(cr['id']),'DELETE');a.call('/admin/doh/zones/'+str(zid),'DELETE',{'version':1})
  assert sql('SELECT count(*) FROM builtin_doh_records WHERE zone_id='+str(zid))=='0'
 print('PASS concurrent record creation/zone deletion does not cascade newly created records',flush=True)

 config=root/'browser.json';config.write_text(json.dumps({'origin':origin,'email':email,'password':secret,'output':str(root)}));config.chmod(0o600)
 subprocess.run(['node',str(Path(__file__).with_name('doh-resolver-browser.mjs')),str(config)],check=True)
 print('PASS combined provider/service controls, shared version updates, two menu items and private-zone grid regression');print('Artifacts:',root)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 server.shutdown();server.server_close();log.close()
