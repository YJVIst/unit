#!/usr/bin/env python3
"""Targeted PostgreSQL/HTTP checks for the built-in DoH provider configuration.
Uses tests/api.py's isolated *_test database fixture; never writes real DNS records.
"""
import http.server,threading,hashlib,math
fixture=__import__('pathlib').Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(__import__('pathlib').Path(__file__).with_name('api.py')),'exec'))
state={'mode':'normal','requests':[],'writes':0,'dns':[]}
KEY='fixture-cloudflare-token-'+'x'*24
class CF(http.server.BaseHTTPRequestHandler):
 def log_message(self,*a):pass
 def do_GET(self):
  state['requests'].append(self.path)
  auth=self.headers.get('Authorization','')
  if auth!='Bearer '+KEY:
   self.send_response(403);self.end_headers();self.wfile.write(('provider must never reflect '+auth).encode());return
  if state['mode']=='redirect':
   self.send_response(302);self.send_header('Location','http://127.0.0.1:19986/trap');self.end_headers();return
  if state['mode']=='rate':
   self.send_response(429);self.end_headers();return
  if state['mode']=='malformed':
   self.send_response(200);self.end_headers();self.wfile.write(b'not-json');return
  if state['mode']=='oversize':
   self.send_response(200);self.end_headers()
   try:self.wfile.write(b'x'*(2*1024*1024+10))
   except (BrokenPipeError,ConnectionResetError):pass
   return
  if '/dns_records' in self.path:
   self.send_response(200);self.send_header('Content-Type','application/json');self.end_headers();self.wfile.write(json.dumps({'success':True,'result':state['dns']}).encode());return
  q=urllib.parse.parse_qs(urllib.parse.urlsplit(self.path).query);page=int(q.get('page',['1'])[0]);assert q.get('per_page')==['50']
  rows=[{'id':f'{i:032x}','name':f'zone{i}.example.test','status':'pending' if i==51 else 'active','account':{'name':'Account '+str(i%2)}} for i in range(1,52)]
  if state['mode']=='empty':rows=[]
  if state['mode']=='repeat':page=1
  data=json.dumps({'success':True,'result':rows[(page-1)*50:page*50],'result_info':{'total_pages':math.ceil(len(rows)/50)}}).encode()
  self.send_response(200);self.send_header('Content-Type','application/json');self.end_headers();self.wfile.write(data)
 def do_POST(self):
  state['writes']+=1
  if '/dns_records' not in self.path:self.send_response(500);self.end_headers();return
  assert self.headers.get('Authorization')=='Bearer '+KEY
  body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));body['id']='a'*32;state['dns']=[body]
  self.send_response(200);self.send_header('Content-Type','application/json');self.end_headers();self.wfile.write(json.dumps({'success':True,'result':body}).encode())
 do_PUT=do_PATCH=do_DELETE=do_POST
server=http.server.ThreadingHTTPServer(('127.0.0.1',19986),CF);threading.Thread(target=server.serve_forever,daemon=True).start()
env['ASTRIVA_DOH_PROVIDER_TEST_URL']='http://127.0.0.1:19986'
def reset():sql("DELETE FROM rate_limits WHERE key LIKE 'doh-%' OR key LIKE 'builtin-doh-settings:%'")
def cfg():return a.call('/admin/doh')[0]
def toggle(on,status=200,version=None):return a.call('/admin/doh','PUT',{'enabled':on,'version':cfg()['version'] if version is None else version},status)[0]
def discover(key=KEY,status=200):return a.call('/admin/doh/cloudflare/zones','POST',{'api_token':key},status)[0]
def save(status=200,**changes):
 c=cfg();b={'api_token':KEY,'zone_id':f'{1:032x}','hostname':'doh','proxied':False,'version':c['version']};b.update(changes)
 return a.call('/admin/doh/cloudflare','PUT',b,status)[0]
try:
 start();a=Client();a.login(email,secret);u=Client();u.call('/register','POST',{'email':'doh-viewer@example.test','name':'viewer','password':'Viewer-password-2026'},201);u.login('doh-viewer@example.test','Viewer-password-2026')
 for c,status in [(Client(),401),(u,403)]:
  c.call('/admin/doh',status=status)
  c.call('/admin/doh','PUT',{'enabled':True,'version':0},status)
  c.call('/admin/doh/cloudflare/zones','POST',{'api_token':KEY},status)
  c.call('/admin/doh/cloudflare','PUT',{'api_token':KEY,'zone_id':f'{1:032x}','hostname':'doh','proxied':True,'version':0},status)
 a.call('/admin/doh','PUT',{'enabled':True,'version':0},403,{'X-CSRF-Token':'bad'})
 a.call('/admin/doh/cloudflare/zones','POST',{'api_token':KEY},403,{'X-CSRF-Token':'bad'})
 a.call('/admin/doh/cloudflare','PUT',{'api_token':KEY,'zone_id':f'{1:032x}','hostname':'doh','proxied':True,'version':0},403,{'X-CSRF-Token':'bad'})
 assert not state['requests'];passed('all new endpoints require administrator authentication and CSRF before contacting Cloudflare')
 old=cfg();assert not old['enabled'] and not old['has_key'] and not old['resolver_ready'];discover(status=400);assert not state['requests']
 legacy=sql('SELECT row_to_json(private_doh_settings)::text FROM private_doh_settings');toggle(True);toggle(False,409,version=old['version']);passed('default-off additive settings, disabled backend gate and stale-version conflict')
 r=discover();assert len(r['zones'])==51 and len(state['requests'])==2;assert any(z['status']=='pending' for z in r['zones']);assert not cfg()['has_key'];passed('all authorized zones paginate across accounts; discovery alone never persists a credential')
 for value in ['', '*','https://doh','doh/path','doh..x','-doh','x'*64,'a\r\nHost:evil']:
  reset();before=len(state['requests']);save(400,hostname=value);assert len(state['requests'])==before
 reset();save(400,zone_id="'; DROP TABLE users;--")
 save(400,zone_id='f'*32);save(400,zone_id=f'{51:032x}')
 assert not cfg()['has_key'];passed('invalid hostnames, injection input, unauthorized zones and inactive zones cannot be saved')
 reset();v=save(hostname=' DoH ',proxied=True);assert v['domain']=='doh.zone1.example.test' and v['proxied'] and v['has_key'] and not v['resolver_ready'];assert KEY not in json.dumps(v)
 encrypted=sql('SELECT credential FROM builtin_doh_settings');assert encrypted.startswith('v1:') and KEY not in encrypted
 save(409,version=v['version']-1);v=save(api_token='',hostname='@',proxied=False);assert v['domain']=='zone1.example.test' and not v['proxied'];assert KEY not in json.dumps(cfg());passed('encrypted persistence, secret redaction, retain-key edits, root-domain support and proxy choice')
 reset();before=cfg();encrypted=sql('SELECT credential FROM builtin_doh_settings');bad_key='invalid-fixture-token-'+'z'*24
 err=discover(bad_key,502);assert bad_key not in json.dumps(err) and 'Bearer' not in json.dumps(err)
 save(502,api_token=bad_key);assert cfg()==before and sql('SELECT credential FROM builtin_doh_settings')==encrypted;passed('invalid replacement token cannot overwrite valid configuration or leak upstream error bodies')
 for mode in ['redirect','rate','malformed','oversize','repeat']:
  reset();state['mode']=mode;discover('',502);assert not any('/trap' in p for p in state['requests'])
 state['mode']='empty';reset();assert discover()['zones']==[];save(400);assert cfg()==before
 state['mode']='normal';passed('redirects, rate limits, malformed/oversized responses, repeated pagination and no-zone tokens fail safely')
 reset();a.call('/admin/doh/cloudflare/zones','POST',{'api_token':'x'*20000},413)
 for _ in range(12):discover('')
 discover('',429);passed('provider request body and per-administrator request frequency are bounded')
 reset();toggle(False);discover('',400);save(400);toggle(True);assert cfg()['has_key'] and cfg()['domain']=='zone1.example.test'
 assert sql('SELECT row_to_json(private_doh_settings)::text FROM private_doh_settings')==legacy
 assert sql('SELECT count(*) FROM private_doh_users')=='0';assert state['writes']==0
 assert KEY not in json.dumps(a.call('/admin/audit')[0]);passed('disable preserves settings; legacy DNSDOH configuration/subscriptions untouched; no provider writes or secret audit entries')
 process.terminate();process.wait(timeout=10);start();assert cfg()['has_key'];discover('');passed('encrypted provider settings and sessions survive controller restart')
 reset()
 if os.environ.get('ASTRIVA_DOH_BROWSER')=='1':
  config=root/'browser.json';config.write_text(json.dumps({'origin':origin,'admin_email':email,'admin_password':secret,'token':KEY,'output':str(root)}));config.chmod(0o600)
  subprocess.run(['node',str(pathlib.Path(__file__).with_name('builtin-doh-browser.mjs')),str(config)],check=True)
 print('ALL',len(checks),'TARGETED BUILT-IN DOH CHECK GROUPS PASSED',flush=True)
 print('Artifacts:',root,flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 server.shutdown();server.server_close();log.close()
