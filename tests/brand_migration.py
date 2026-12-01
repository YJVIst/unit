#!/usr/bin/env python3
"""Exercise real filesystem moves and rollback inside a private mount namespace."""
import sys,os,pathlib,tempfile,subprocess,json,importlib.util,shutil,contextlib
P=pathlib.Path
if len(sys.argv)==1:
 with tempfile.TemporaryDirectory(prefix='astriva-brand-test-') as folder:
  subprocess.run(['unshare','--mount','--propagation','private',sys.executable,__file__,folder],check=True)
 sys.exit()
root=P(sys.argv[1]);source=P(__file__).resolve().parent.parent
# Bind only inside this private namespace; no host service or user changes occur.
for path in ['/etc','/var/lib','/usr/local/lib','/run','/opt']:
 f=root/path.lstrip('/');f.mkdir(parents=True,exist_ok=True);subprocess.run(['mount','--bind',str(f),path],check=True)
sp=importlib.util.spec_from_file_location('maintenance',source/'deploy/maintenance.py');m=importlib.util.module_from_spec(sp);sp.loader.exec_module(m)
def write(p,raw,mode=0o600):
 p=P(p);p.parent.mkdir(parents=True,exist_ok=True);p.write_bytes(raw if isinstance(raw,bytes) else raw.encode());p.chmod(mode)
class Response:
 status=200
 def __enter__(self):return self
 def __exit__(self,*a):pass
class HTTP:
 def open(self,*a,**kw):return Response()
m.urllib.request.build_opener=lambda *a:HTTP();m.time.sleep=lambda _:None
class Result:returncode=0
m.subprocess.run=lambda *a,**kw:Result()
for role,fail in [('controller',False),('agent',False),('controller',True),('agent',True)]:
 for path in ['/etc','/var/lib','/usr/local/lib','/run','/opt']:
  for item in P(path).iterdir():
   if item.is_dir() and not item.is_symlink():shutil.rmtree(item)
   else:item.unlink()
 old='yjunit' if role=='controller' else 'yjunit-agent';new=old.replace('yjunit','astriva');base=P('/opt/site/.yjunit') if role=='controller' else P('/var/lib/yjunit-agent')
 write('/etc/passwd',f'root:x:0:0:root:/root:/bin/bash\n{old}:x:2001:2001::{base}:/usr/sbin/nologin\n');write('/etc/group',f'root:x:0:\n{old}:x:2001:\n')
 binary=base/'bin/yjunit' if role=='controller' else P('/usr/local/lib/yjunit-agent/yjunit-agent');data=base/'maintenance' if role=='controller' else P('/var/lib/yjunit-agent-maintenance')
 env=base/'yjunit.env';config=P('/etc/'+old+'/maintenance.json');agent=P('/etc/yjunit-agent/config.json')
 cfg={'role':role,'service':old+'.service','binary':str(binary),'data':str(data)}
 credentials={'DATABASE_URL':'postgres://yjunit:unchanged@127.0.0.1/yjunit','YJUNIT_DATA_KEY':'ab'*32,'YJUNIT_ORIGIN':'https://yjunit.example.test','YJUNIT_LISTEN':'127.0.0.1:18220','YJUNIT_RELEASE_DIR':'/run/yjunit-app/releases'}
 if role=='controller':
  cfg.update(env=str(env),releases=str(base/'releases'),socket='/run/yjunit-maintenance/control.sock',health='http://127.0.0.1:18220/api/health');write(env,''.join(k+'='+v+'\n' for k,v in credentials.items()))
 else:
  write('/etc/sysctl.d/90-yjunit-network.conf','# Managed by YJunit network tuning\nnet.core.default_qdisc=fq\n',0o644)
  cfg['agent_config']=str(agent);write(agent,json.dumps({'controller':'https://yjunit.example.test','token':'cd'*32,'data_dir':str(base),'core_path':'/usr/local/lib/yjunit-agent/sing-box'}),0o640);write(agent.parent/'managed-by-yjunit','')
 write(binary,b'fixture binary',0o755);write(config,json.dumps(cfg));write(base/'usage.json',b'UNFLUSHED-JOURNAL-123');write(data/'jobs/receipt.json',json.dumps({'state':'succeeded','id':'previous'}))
 worker='controller.py' if role=='controller' else 'agent.py';write('/usr/local/lib/yjunit-maintenance/'+worker,b'worker',0o755)
 if role=='agent':write('/usr/local/lib/yjunit-maintenance/uninstall-agent.py',b'uninstaller',0o755)
 units=[old+'.service','yjunit-maintenance.service' if role=='controller' else 'yjunit-agent-updater.service']
 text=f'[Service]\nUser={old}\nGroup={old}\nEnvironmentFile={env}\nExecStart={binary} serve\nEnvironment="YJUNIT_ORIGIN=https://yjunit.example.test"\n'
 write('/etc/systemd/system/'+units[0],text,0o644);write('/etc/systemd/system/'+units[1],f'ExecStart=/usr/bin/python3 /usr/local/lib/yjunit-maintenance/{worker} --config {config}',0o644)
 before={p:p.read_bytes() for p in [config,binary,base/'usage.json',data/'jobs/receipt.json',env if role=='controller' else agent]}
 def run(args,**kw):
  if fail and args[:3]==['systemctl','start',new+'.service']:raise m.Failure('injected startup failure')
  return b''
 m.run=run
 if fail:
  try:m.brand_migrate(config)
  except m.Failure as e:assert str(e)=='injected startup failure'
  else:raise AssertionError('Failure must roll back')
  if role=='agent':assert P('/etc/sysctl.d/90-yjunit-network.conf').read_text().startswith('# Managed by YJunit') and not P('/etc/sysctl.d/90-astriva-network.conf').exists()
  assert all(p.read_bytes()==v for p,v in before.items());assert not P('/etc/systemd/system/'+new+'.service').exists()
 else:
  m.brand_migrate(config);nc=P('/etc/'+new+'/maintenance.json');got=json.loads(nc.read_text());assert got['service']==new+'.service'
  assert P(got['binary']).read_bytes()==before[binary];nb=P('/opt/site/.astriva') if role=='controller' else P('/var/lib/astriva-agent');assert (nb/'usage.json').read_bytes()==before[base/'usage.json'];assert P(got['data'],'jobs/receipt.json').read_bytes()==before[data/'jobs/receipt.json']
  if role=='controller':
   e=dict(line.split('=',1) for line in P(got['env']).read_text().splitlines());assert e['DATABASE_URL']==credentials['DATABASE_URL'];assert e['ASTRIVA_DATA_KEY']==credentials['YJUNIT_DATA_KEY'];assert e['ASTRIVA_ORIGIN']==credentials['YJUNIT_ORIGIN'];assert e['ASTRIVA_RELEASE_DIR']=='/run/astriva-app/releases'
  else:
   a=json.loads(P(got['agent_config']).read_text());assert a['token']=='cd'*32 and a['controller']=='https://yjunit.example.test' and a['data_dir']=='/var/lib/astriva-agent';assert P(got['agent_config']).stat().st_mode&0o777==0o640;assert P('/etc/sysctl.d/90-astriva-network.conf').read_text().startswith('# Managed by Astriva');assert not P('/etc/sysctl.d/90-yjunit-network.conf').exists()
  assert 'https://yjunit.example.test' in P('/etc/systemd/system/'+new+'.service').read_text();assert not config.exists()
 print('PASS',role,'rollback' if fail else 'migration','credentials, custom domains, journals and receipts preserved')
