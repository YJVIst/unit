#!/usr/bin/env python3
"""GitHub permits missing/null release bodies; empty notes must not break updates."""
import importlib.util,json,pathlib
p=pathlib.Path(__file__).resolve().parent.parent/'deploy/maintenance.py'
spec=importlib.util.spec_from_file_location('maintenance',p);m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m)
for node in [False,True]:
 for body in [None,'',' ','Release notes','x'*13000]:
  response={'tag_name':'v0.20.1','draft':False,'prerelease':False,'html_url':'https://github.com/example/release','published_at':'2026-11-07T00:00:00Z','assets':[],'body':body}
  m.remote=lambda *args:json.dumps(response).encode()
  assert m.release(force=True,node=node)['notes']==(body or '')[:12000]
 response.pop('body');assert m.release(force=True,node=node)['notes']==''
print('PASS missing/null/empty/whitespace/text/long release notes for controller and node update checks')
