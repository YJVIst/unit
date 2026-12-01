#!/usr/bin/env python3
"""Continue the isolated scale fixture with sustained mixed workloads and large batches."""
import json,pathlib,sys,os,subprocess,urllib.request,urllib.error,urllib.parse,time,uuid,hashlib,concurrent.futures,statistics,random
meta=json.loads(pathlib.Path(sys.argv[2]).read_text());env=meta['env'];dsn=urllib.parse.urlsplit(env['DATABASE_URL']);assert dsn.path.endswith('_test');origin=meta['origin'];root=pathlib.Path(sys.argv[2]).parent

def sql(q):
 p=subprocess.run(['psql','-h',dsn.hostname,'-p',str(dsn.port),'-U',dsn.username,'-d',dsn.path[1:],'-At','-v','ON_ERROR_STOP=1'],input=q,text=True,capture_output=True,env={**env,'PGPASSWORD':urllib.parse.unquote(dsn.password)});assert p.returncode==0,p.stderr;return p.stdout.strip()
def call(path,body=None,token=None):
 h={'Content-Type':'application/json'}
 if token:h['Authorization']='Bearer '+token
 req=urllib.request.Request(origin+'/api'+path,data=None if body is None else json.dumps(body).encode(),headers=h)
 try:r=urllib.request.urlopen(req,timeout=60)
 except urllib.error.HTTPError as e:raise AssertionError((path,e.code,e.read()[:300]))
 return json.loads(r.read())
log=(root/'mixed-server.log').open('w');proc=subprocess.Popen([sys.argv[1],'serve'],env=env,stdout=log,stderr=log);report={'agents':1000,'cycles':5,'concurrency':64,'samples':[]};runs=[str(uuid.uuid4()) for _ in range(1000)];tokens=[uuid.uuid4().hex*2 for _ in runs]
try:
 for _ in range(100):
  try:call('/health');break
  except Exception:time.sleep(.1)
 sql('DELETE FROM rate_limits;')
 values=','.join(f"({10000+i},decode('{hashlib.sha256(t.encode()).hexdigest()}','hex'))" for i,t in enumerate(tokens));sql('UPDATE servers s SET token_hash=x.hash FROM (VALUES '+values+')x(id,hash) WHERE s.id=x.id;')
 before=json.loads(sql("SELECT json_build_object('upload',sum(upload),'download',sum(download)) FROM grants WHERE id BETWEEN 10000 AND 11000"))
 samples=[]
 def agent(i,k):
  started=time.perf_counter();token=tokens[i];nid=10000+i
  devices=call('/agent/devices',{'devices':[{'grant_id':nid,'node_id':nid,'ip':f'203.0.{i//250}.{i%250+1}'}]},token);assert not devices['denied']
  records=[{'run_id':runs[i],'grant_id':g,'node_id':nid,'multiplier_bps':10000+i%3*5000,'upload':k*101,'download':k*203} for g in [nid,11000]]
  call('/agent/heartbeat',{'version':'0.5.0','core_version':'fixture','revision':'mixed','running':True,'error':'','usage':records},token)
  config=call('/agent/config',token=token);assert len(config['nodes'])==1
  return time.perf_counter()-started
 for k in range(1,6):
  start=time.perf_counter();order=list(range(1000));random.Random(k).shuffle(order)
  with concurrent.futures.ThreadPoolExecutor(max_workers=64) as pool:durations=list(pool.map(lambda i:agent(i,k),order))
  duration=time.perf_counter()-start;times=sorted(durations);v={'cycle':k,'requests':3000,'seconds':round(duration,3),'rps':round(3000/duration,1),'agent_cycle_p95_ms':round(times[949]*1000,2),'agent_cycle_max_ms':round(max(times)*1000,2)};report['samples'].append(v);print('mixed',v,flush=True)
  assert max(times)<10,'A cycle exceeded the device lease safety budget'
  samples.extend(durations)
 after=json.loads(sql("SELECT json_build_object('upload',sum(upload),'download',sum(download)) FROM grants WHERE id BETWEEN 10000 AND 11000"))
 expected_up=2*sum(505*(10000+i%3*5000)//10000 for i in range(1000));expected_down=2*sum(1015*(10000+i%3*5000)//10000 for i in range(1000));assert after['upload']-before['upload']==expected_up and after['download']-before['download']==expected_down
 report['exact_counters']=True;report['requests']=15000
 # One 1000-node server; 2000 metering entries in one request, with duplicate entries coalesced.
 token=uuid.uuid4().hex*2;sql(f"INSERT INTO servers(id,name,host,ssh_port,fingerprint,token_hash) VALUES(12000,'单机千节点压力测试','198.19.0.1',22,'fixture',decode('{hashlib.sha256(token.encode()).hexdigest()}','hex')); UPDATE nodes SET server_id=12000,port=20000+(id-10000) WHERE id BETWEEN 10000 AND 10999;")
 t=time.perf_counter();cfg=call('/agent/config',token=token);report['single_server_1000_nodes_config_ms']=round((time.perf_counter()-t)*1000,2);assert len(cfg['nodes'])==1000
 run=str(uuid.uuid4());records=[{'run_id':run,'grant_id':11000,'node_id':10000+i,'multiplier_bps':10000+i%3*5000,'upload':1001,'download':2003} for i in range(1000)];payload={'version':'0.5.0','core_version':'fixture','revision':cfg['revision'],'running':True,'error':'','usage':records+records}
 before=sql('SELECT upload||\',\'||download FROM grants WHERE id=11000').split(',');t=time.perf_counter();call('/agent/heartbeat',payload,token);call('/agent/heartbeat',payload,token);report['large_batch_2000_entries_and_duplicate_ms']=round((time.perf_counter()-t)*1000,2);after=sql('SELECT upload||\',\'||download FROM grants WHERE id=11000').split(',');assert int(after[0])-int(before[0])==sum(1001*(10000+i%3*5000)//10000 for i in range(1000));assert int(after[1])-int(before[1])==sum(2003*(10000+i%3*5000)//10000 for i in range(1000));report['large_batch_exact']=True
 # Restore 1000 distributed nodes for UI tests; keep counters and historical permissions for inspection.
 sql("UPDATE nodes SET server_id=id,port=20443 WHERE id BETWEEN 10000 AND 10999; DELETE FROM servers WHERE id=12000 AND NOT EXISTS(SELECT 1 FROM server_grants WHERE server_id=12000);")
 sql("UPDATE servers SET deleted=true,enabled=false WHERE id=12000; UPDATE servers SET name=repeat('长名称',20) WHERE id=10000; UPDATE nodes SET name=repeat('节点名',20) WHERE id=10000;")
 rss=pathlib.Path(f'/proc/{proc.pid}/status').read_text();report['controller_memory']=[l for l in rss.splitlines() if l.startswith(('VmRSS:','VmHWM:','Threads:'))]
 text=log.name;log.flush();assert 'deadlock detected' not in pathlib.Path(text).read_text();report['deadlocks']=0
 (root/'mixed-report.json').write_text(json.dumps(report,indent=2));print('PASS mixed 15,000 requests, exact counters, 1000-node single-server configuration and duplicate 2000-entry batches',flush=True)
finally:proc.terminate();proc.wait(timeout=10);log.close()
