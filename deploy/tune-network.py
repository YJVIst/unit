#!/usr/bin/env python3
"""Opt-in BBR/FQ tuning. Owns only recorded changes; never alters firewall/routing.
Python 3.9+, root, Linux. Kernel upgrades/reboots are deliberately not performed.
"""
import argparse,fcntl,json,math,os,pathlib,subprocess,tempfile,time
MIB=1024*1024
MARKER='# Managed by Astriva network tuning\n'
STATE=pathlib.Path('/etc/astriva-agent/network-tuning-state.json')
CONF=pathlib.Path('/etc/sysctl.d/90-astriva-network.conf')
MODULES=pathlib.Path('/etc/modules-load.d/astriva-network.conf')
REPORT=pathlib.Path('/var/lib/astriva-agent/network-tuning.json')
def run(args):
 p=subprocess.run(args,capture_output=True,text=True,timeout=15)
 if p.returncode:raise RuntimeError((p.stderr.strip() or p.stdout.strip() or 'command failed')[:240])
 return ' '.join(p.stdout.split()) if args[:2]==['sysctl','-n'] else p.stdout.strip()
def atomic(path,text,mode=0o600):
 path.parent.mkdir(parents=True,exist_ok=True)
 fd,name=tempfile.mkstemp(prefix='.astriva-',dir=path.parent)
 try:
  os.fchmod(fd,mode)
  with os.fdopen(fd,'w') as f:f.write(text);f.flush();os.fsync(f.fileno())
  os.replace(name,path)
 finally:
  if os.path.exists(name):os.unlink(name)
def hardware():
 memory=256*MIB;cpus=max(1,len(os.sched_getaffinity(0)))
 for line in pathlib.Path('/proc/meminfo').read_text().splitlines():
  if line.startswith('MemTotal:'):memory=int(line.split()[1])*1024
 for line in pathlib.Path('/proc/self/cgroup').read_text().splitlines():
  _,controllers,relative=line.split(':',2)
  base=pathlib.Path('/sys/fs/cgroup')
  if controllers:
   if 'memory' not in controllers.split(','):continue
   base=base/'memory';names=['memory.limit_in_bytes']
  else:names=['memory.max','memory.high']
  rel=pathlib.Path(relative.lstrip('/'));current=base if '..' in rel.parts else base/rel
  while current==base or base in current.parents:
   for name in names:
    try:memory=min(memory,int((current/name).read_text().strip()))
    except (OSError,ValueError):pass
   try:
    quota,period=(current/'cpu.max').read_text().split()
    if quota!='max':cpus=min(cpus,max(1,math.ceil(int(quota)/int(period))))
   except (OSError,ValueError):pass
   if current==base:break
   current=current.parent
 return cpus,memory
def profile(cpus,memory,old):
 cap=(4 if memory<512*MIB else 8 if memory<=2*1024*MIB else 16 if memory<=8*1024*MIB else 32)*MIB
 result={'net.ipv4.tcp_congestion_control':'bbr','net.core.default_qdisc':'fq','net.ipv4.tcp_moderate_rcvbuf':'1','net.ipv4.tcp_mtu_probing':'1'}
 for key in ['net.ipv4.tcp_rmem','net.ipv4.tcp_wmem']:
  if key in old:
   values=list(map(int,old[key].split()));result[key]=' '.join(map(str,[values[0],values[1],max(cap,values[0],values[1])]))
 for key in ['net.core.rmem_max','net.core.wmem_max']:
  if key in old:result[key]=str(max(cap,int(old[key])))
 for key,target in [('net.core.somaxconn',max(1024,min(cpus*512,8192))),('net.ipv4.tcp_max_syn_backlog',max(1024,min(cpus*512,8192)))]:
  if key in old:result[key]=str(max(int(old[key]),target))
 return {k:v for k,v in result.items() if k in old}
def qdisc_plan(device,items):
 """Only automatic stock queues (handle 0:). Never replace custom classes/root mq."""
 result=[]
 for q in items:
  if q.get('handle')!='0:' or not q.get('root') or q.get('kind') not in ['fq_codel','pfifo_fast']:continue
  where=['root'] if q.get('root') else ['parent',q['parent']] if q.get('parent') else []
  if not where:continue
  options=q.get('options',{});restore=['tc','qdisc','replace','dev',device,*where,q['kind']]
  if q['kind']=='fq_codel':
   supported={'limit','flows','quantum','target','interval','ecn','memory_limit','drop_batch'}
   if set(options)-supported:continue
   for name,value in options.items():
    if name=='ecn':restore+=['ecn' if value else 'noecn']
    elif name in ['target','interval']:restore += [name,str(value)+'us']
    else:restore += [name,str(value)]
  result.append({'device':device,'where':where,'before':q,'restore':restore,'apply':['tc','qdisc','replace','dev',device,*where,'handle','7f01:','fq']})
 return result
def current_queue(item):
 rows=json.loads(run(['tc','-j','qdisc','show','dev',item['device']]))
 return next((q for q in rows if (q.get('root') if item['where']==['root'] else q.get('parent')==item['where'][1])),None)
def restore(state):
 warnings=[]
 for key,value in reversed(list(state.get('before',{}).items())):
  try:
   current=run(['sysctl','-n',key])
   if current==state['applied'].get(key):run(['sysctl','-w',key+'='+value])
   elif current!=value:warnings.append('保留外部修改：'+key)
  except Exception as e:warnings.append('参数恢复失败：'+str(e))
 for item in reversed(state.get('queues',[])):
  try:
   q=current_queue(item)
   if q==item.get('applied') or (state.get('phase')=='applying' and 'applied' not in item and q and q.get('kind')=='fq' and q.get('handle')=='7f01:'):
    if item['where']==['root'] and item['before'].get('handle')=='0:' and state.get('before',{}).get('net.core.default_qdisc')==item['before']['kind']:
     # Deleting an owned root reattaches the kernel default with its original
     # automatic handle and exact timing values, rather than a user-created queue.
     run(['tc','qdisc','del','dev',item['device'],'root'])
     if current_queue(item)!=item['before']:
      run(item['restore']);warnings.append('默认队列已恢复类型与参数，但自动队列状态不同：'+item['device'])
    else:run(item['restore'])
   elif q!=item['before']:warnings.append('保留已被外部修改的队列：'+item['device'])
  except Exception as e:warnings.append('队列恢复失败：'+str(e))
 for path in [CONF,MODULES]:
  if path.exists():
   if path.read_text().startswith(MARKER):path.unlink()
   else:warnings.append('保留非本工具配置：'+str(path))
 if not warnings:STATE.unlink(missing_ok=True)
 return warnings
def tune(enabled):
 state=json.loads(STATE.read_text()) if STATE.exists() else None
 if state and state.get('phase')=='applying':
  warnings=restore(state)
  if warnings:return {'status':'failed','message':'上次变更尚未完整恢复','warnings':warnings}
  state=None
 if not enabled:
  warnings=restore(state) if state else []
  return {'status':'partial' if warnings else 'restored' if state else 'unchanged','message':'已恢复本工具管理的配置' if state and not warnings else '未启用网络调优','warnings':warnings}
 for path in [CONF,MODULES]:
  if path.exists() and (not state or not path.read_text().startswith(MARKER)):raise RuntimeError('配置文件已存在且不属于本次管理：'+str(path))
 for module in ['tcp_bbr','sch_fq']:
  try:run(['modprobe',module])
  except (OSError,RuntimeError):pass # Built-in modules do not need modprobe.
 if 'bbr' not in run(['sysctl','-n','net.ipv4.tcp_available_congestion_control']).split():
  return {'status':'unsupported','message':'当前内核未提供 BBR，未更换内核或修改网络参数'}
 cpus,memory=hardware();old={};warnings=[]
 keys=['net.ipv4.tcp_congestion_control','net.core.default_qdisc','net.ipv4.tcp_moderate_rcvbuf','net.ipv4.tcp_mtu_probing','net.ipv4.tcp_rmem','net.ipv4.tcp_wmem','net.core.rmem_max','net.core.wmem_max','net.core.somaxconn','net.ipv4.tcp_max_syn_backlog']
 for key in keys:
  try:old[key]=run(['sysctl','-n',key])
  except (OSError,RuntimeError):warnings.append('参数不可用：'+key)
 if any(k not in old for k in keys[:2]):raise RuntimeError('缺少 BBR/FQ 配置权限或内核参数')
 target=profile(cpus,memory,old);queues=[];interfaces=[]
 try:
  routes=json.loads(run(['ip','-j','route','show','default']))+json.loads(run(['ip','-j','-6','route','show','default']))
  interfaces=sorted({r['dev'] for r in routes if r.get('dev') and r['dev']!='lo'})
  for device in interfaces:
   rows=json.loads(run(['tc','-j','qdisc','show','dev',device]));planned=qdisc_plan(device,rows)
   # Root filters can depend on queue handles; preserve such configurations.
   if json.loads(run(['tc','-j','filter','show','dev',device,'root'])):planned=[]
   queues+=planned
   if not planned and not any(q.get('kind')=='fq' for q in rows):warnings.append('保留现有队列：'+device)
 except (OSError,RuntimeError,ValueError) as e:warnings.append('当前接口 FQ 未完整配置：'+str(e))
 if not interfaces:warnings.append('未发现默认路由接口，FQ 默认值仅作用于后续创建的接口')
 if state:
  # Reinstall is idempotent; preserve the first baseline and externally modified values.
  for key,value in list(target.items()):
   if key in state['applied'] and old[key]!=state['applied'][key]:
    warnings.append('保留外部修改：'+key);target.pop(key)
  baseline={**old,**state['before']};previous=state.get('queues',[])
 else:baseline=old;previous=[]
 managed={'phase':'applying','before':{k:baseline[k] for k in target},'applied':target,'queues':previous+queues}
 atomic(STATE,json.dumps(managed,indent=2))
 try:
  for key,value in target.items():
   run(['sysctl','-w',key+'='+value])
   if run(['sysctl','-n',key])!=value:raise RuntimeError('参数写入核验失败：'+key)
  for item in queues:
   run(item['apply']);item['applied']=current_queue(item)
   if not item['applied'] or item['applied'].get('kind')!='fq':raise RuntimeError('FQ 应用核验失败')
   atomic(STATE,json.dumps(managed,indent=2))
  atomic(CONF,MARKER+''.join(k+' = '+v+'\n' for k,v in target.items()),0o644)
  atomic(MODULES,MARKER+'tcp_bbr\nsch_fq\n',0o644)
  managed['phase']='applied';atomic(STATE,json.dumps(managed,indent=2))
 except Exception as e:
  warnings+=restore(managed)
  return {'status':'failed','message':'调优失败，已尝试恢复原配置：'+str(e),'warnings':warnings}
 return {'status':'partial' if warnings else 'applied','message':'BBR/FQ 配置完成' if not warnings else 'BBR/FQ 部分配置已应用，请查看详情','cpus':cpus,'memory_bytes':memory,'parameters':target,'interfaces':interfaces,'warnings':warnings}
def main():
 parser=argparse.ArgumentParser();parser.add_argument('--config',required=True);args=parser.parse_args()
 if os.geteuid()!=0:raise SystemExit('root required')
 STATE.parent.mkdir(parents=True,exist_ok=True)
 with (STATE.parent/'network-tuning.lock').open('a') as lock:
  fcntl.flock(lock,fcntl.LOCK_EX)
  try:
   config=json.loads(pathlib.Path(args.config).read_text());enabled=config.get('enable_bbr',False)
   if not isinstance(enabled,bool):raise ValueError('enable_bbr must be boolean')
   report=tune(enabled)
  except Exception as e:report={'status':'failed','message':str(e)[:300]}
  report['checked_at']=int(time.time());atomic(REPORT,json.dumps(report,ensure_ascii=False,indent=2),0o644)
  print('ASTRIVA_NETWORK_RESULT='+json.dumps(report,ensure_ascii=False,separators=(',',':')))
if __name__=='__main__':main()
