#!/usr/bin/env python3
"""Exercise the actual maintenance poll loop without touching services or waiting."""
import ast,pathlib,types,urllib.error
source=pathlib.Path(__file__).parents[1]/'deploy/maintenance.py';tree=ast.parse(source.read_text())
fn=next(n for n in tree.body if isinstance(n,ast.FunctionDef) and n.name=='agent_main')
loop=next(n for n in fn.body if isinstance(n,ast.While))
code=compile(ast.fix_missing_locations(ast.Module(body=[loop],type_ignores=[])),str(source),'exec')
class End(BaseException):pass
class Empty:
 def exists(self):return False
for status,delay in [(401,300),(403,300),(500,15),(None,15)]:
 calls=[];sleeps=[]
 def request(path):
  calls.append(path)
  if status:raise urllib.error.HTTPError('https://fixture.test',status,'fixture',{},None)
  return {}
 def sleep(seconds):sleeps.append(seconds);raise End()
 scope={'agent_request':request,'state':Empty(),'time':types.SimpleNamespace(sleep=sleep),'urllib':__import__('urllib'),'json':__import__('json')}
 try:exec(code,scope)
 except End:pass
 assert sleeps==[delay],(status,sleeps)
 assert calls==(['retirement'] if status else ['retirement','update']),calls
print('PASS real updater polling loop: revoked credentials back off; retirement remains first; normal/network-error polling retained')
