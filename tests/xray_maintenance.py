#!/usr/bin/env python3
"""Exercise privileged update migration/rollback with isolated files and no services/network."""
import importlib.util,json,pathlib,tempfile
root=pathlib.Path(__file__).resolve().parent.parent
spec=importlib.util.spec_from_file_location('maintenance',root/'deploy/maintenance.py');m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m)
with tempfile.TemporaryDirectory(prefix='yjunit-xray-maintenance-') as tmp:
 p=pathlib.Path(tmp);m.ROOT=p/'state';m.ROOT.mkdir();(m.ROOT/'work').mkdir();binary=p/'bin';binary.mkdir();(binary/'astriva-agent').write_text('0.10.0');(binary/'sing-box').write_text('1.14.4-yjunit.5');journal=b'pending cumulative accounting';(binary/'usage.json').write_bytes(journal)
 m.CFG={'binary':str(binary/'astriva-agent'),'agent_config':str(p/'config.json')};bundle=p/'bundle';(bundle/'releases').mkdir(parents=True);(bundle/'releases'/('xray-linux-'+m.arch())).write_text('26.10.29-yjunit.1')
 expected={'agent':'0.10.0','core':'1.14.4-yjunit.5','xray':'26.10.29-yjunit.1'}
 m.bundle=lambda version,work,node=False:(bundle,{'components':expected})
 m.command_version=lambda path,core=False:pathlib.Path(path).read_text()
 events=[];m.service=lambda action:events.append(action)
 def health(components):
  assert (binary/'astriva-agent').read_text()==components['agent']
  if components.get('xray'):assert (binary/'xray').read_text()==components['xray']
 m.agent_health=health
 def stop_loop(*args):raise KeyboardInterrupt
 m.agent_request=stop_loop
 job={'id':'test','version':'v0.11.0','state':'succeeded','message':'old updater completed','previous':{'agent':'0.9.0','core':'1.14.4-yjunit.5'}}
 (m.ROOT/'agent-job.json').write_text(json.dumps(job))
 try:m.agent_main()
 except KeyboardInterrupt:pass
 assert (binary/'xray').read_text()==expected['xray'] and events==['stop','start']
 assert (binary/'usage.json').read_bytes()==journal
 backup=m.ROOT/'rollback'/'test';backup.mkdir(parents=True);(backup/'astriva-agent').write_text('0.9.0');(backup/'sing-box').write_text('1.14.4-yjunit.5')
 job['xray_changed']=True;m.agent_rollback(job)
 assert not (binary/'xray').exists() and (binary/'astriva-agent').read_text()=='0.9.0'
 assert (binary/'usage.json').read_bytes()==journal and job['rolled_back']
 print('PASS legacy updater migration installs pinned Xray; rollback removes newly introduced core without rewinding accounting')
