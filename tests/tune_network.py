#!/usr/bin/env python3
"""Deterministic installer tests; never changes this machine's networking."""
import importlib.util,pathlib,tempfile,unittest,json,copy
spec=importlib.util.spec_from_file_location('tune',pathlib.Path(__file__).resolve().parents[1]/'deploy/tune-network.py');m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m)
class Tuning(unittest.TestCase):
 def setUp(self):
  self.temp=tempfile.TemporaryDirectory();self.root=pathlib.Path(self.temp.name)
  for name in ['STATE','CONF','MODULES','REPORT']:setattr(m,name,self.root/name)
  self.before={'net.ipv4.tcp_available_congestion_control':'reno cubic bbr','net.ipv4.tcp_congestion_control':'cubic','net.core.default_qdisc':'fq_codel','net.ipv4.tcp_moderate_rcvbuf':'1','net.ipv4.tcp_mtu_probing':'0','net.ipv4.tcp_rmem':'4096 131072 6291456','net.ipv4.tcp_wmem':'4096 16384 4194304','net.core.rmem_max':'212992','net.core.wmem_max':'212992','net.core.somaxconn':'4096','net.ipv4.tcp_max_syn_backlog':'2048'}
  self.values=dict(self.before);self.original={'kind':'fq_codel','handle':'0:','root':True,'options':{'limit':10240,'target':5000,'interval':100000,'ecn':True}};self.q=copy.deepcopy(self.original);self.calls=[];self.fail_key=None;m.run=self.command;m.hardware=lambda:(2,2*1024*m.MIB)
 def tearDown(self):self.temp.cleanup()
 def command(self,args):
  self.calls.append(args)
  if args[0]=='modprobe':return ''
  if args[:2]==['sysctl','-n']:return self.values[args[2]]
  if args[:2]==['sysctl','-w']:
   key,value=args[2].split('=',1)
   if self.fail_key==key:self.fail_key=None;raise RuntimeError('simulated permission failure')
   self.values[key]=value;return ''
  if args[0]=='ip':return json.dumps([{'dev':'eth0'}]) if '-6' not in args else '[]'
  if args[:3]==['tc','-j','filter']:return '[]'
  if args[:3]==['tc','-j','qdisc']:return json.dumps([self.q])
  if args[:3]==['tc','qdisc','del']:
   self.q=copy.deepcopy(self.original);return ''
  if args[:3]==['tc','qdisc','replace']:
   self.q={'kind':'fq','handle':'7f01:','root':True,'options':{}} if args[-1]=='fq' else copy.deepcopy(self.original);return ''
  raise AssertionError(args)
 def test_disabled_is_noop(self):
  self.assertEqual(m.tune(False)['status'],'unchanged');self.assertEqual(self.calls,[]);self.assertFalse(m.STATE.exists())
 def test_hardware_profiles_and_no_inflated_initial_buffers(self):
  for cpus,ram,cap in [(1,256*m.MIB,4),(2,2*1024*m.MIB,8),(8,8*1024*m.MIB,16),(64,64*1024*m.MIB,32)]:
   p=m.profile(cpus,ram,self.before);self.assertEqual(p['net.ipv4.tcp_rmem'],f'4096 131072 {cap*m.MIB}');self.assertLessEqual(int(p['net.ipv4.tcp_max_syn_backlog']),8192)
 def test_enable_reinstall_and_restore(self):
  self.assertEqual(m.tune(True)['status'],'applied');self.assertEqual(self.q['kind'],'fq');self.assertEqual(self.values['net.ipv4.tcp_congestion_control'],'bbr')
  self.assertEqual(m.tune(True)['status'],'applied');self.assertEqual(json.loads(m.STATE.read_text())['before']['net.ipv4.tcp_congestion_control'],'cubic')
  self.assertEqual(m.tune(False)['status'],'restored');self.assertEqual(self.values,self.before);self.assertEqual(self.q,self.original);self.assertFalse(m.CONF.exists());self.assertFalse(m.STATE.exists())
 def test_partial_write_failure_rolls_back(self):
  self.fail_key='net.ipv4.tcp_rmem';self.assertEqual(m.tune(True)['status'],'failed');self.assertEqual(self.values,self.before);self.assertFalse(m.CONF.exists());self.assertFalse(m.STATE.exists())
 def test_unsupported_leaves_values_untouched(self):
  self.values['net.ipv4.tcp_available_congestion_control']='reno cubic';before=dict(self.values)
  self.assertEqual(m.tune(True)['status'],'unsupported');self.assertEqual(before,self.values);self.assertFalse(m.STATE.exists())
 def test_preserve_other_administrator_changes(self):
  m.tune(True);self.values['net.core.somaxconn']='10000';m.tune(True);self.assertNotIn('net.core.somaxconn',json.loads(m.STATE.read_text())['applied']);m.tune(False);self.assertEqual(self.values['net.core.somaxconn'],'10000')
 def test_custom_queues_and_foreign_files_are_not_overwritten(self):
  self.q={'kind':'htb','root':True,'handle':'1:'};self.assertEqual(m.tune(True)['status'],'partial');self.assertEqual(self.q['kind'],'htb');m.tune(False)
  m.CONF.write_text('# administrator configuration\n')
  with self.assertRaises(RuntimeError):m.tune(True)
  self.assertEqual(m.CONF.read_text(),'# administrator configuration\n')
 def test_recover_interrupted_application(self):
  m.tune(True);state=json.loads(m.STATE.read_text());state['phase']='applying';m.atomic(m.STATE,json.dumps(state))
  m.tune(False);self.assertEqual(self.values,self.before);self.assertEqual(self.q,self.original)
 def test_interrupted_queue_change_is_identifiable_and_restored(self):
  m.tune(True);state=json.loads(m.STATE.read_text());state['phase']='applying';state['queues'][0].pop('applied');m.atomic(m.STATE,json.dumps(state))
  self.assertEqual(m.tune(False)['status'],'unchanged');self.assertEqual(self.q,self.original)
 def test_external_queue_change_is_preserved(self):
  m.tune(True);self.q['options']={'limit':5000};before=copy.deepcopy(self.q)
  self.assertEqual(m.tune(False)['status'],'partial');self.assertEqual(self.q,before)
 def test_multiqueue_children_are_preserved(self):
  rows=[{'kind':'mq','root':True,'handle':'0:'},{'kind':'fq_codel','parent':':1','handle':'0:'}]
  self.assertEqual(m.qdisc_plan('eth0',rows),[])
if __name__=='__main__':unittest.main()
