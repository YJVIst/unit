#!/usr/bin/env python3
"""Private update authorization boundaries; no external access or services."""
import importlib.util,json,pathlib,tempfile,urllib.request,urllib.error,io
root=pathlib.Path(__file__).resolve().parent.parent
spec=importlib.util.spec_from_file_location('maintenance',root/'deploy/maintenance.py');m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m)
with tempfile.TemporaryDirectory() as tmp:
 m.ROOT=pathlib.Path(tmp);m.CFG={'role':'controller'}
 real=m.remote
 def valid(url,limit,**kwargs):
  repo=url.removeprefix('https://api.github.com/repos/')
  if repo.endswith('/releases?per_page=1'):return b'[]'
  assert repo in (m.REPO,m.NODE_REPO)
  return json.dumps({'full_name':repo,'private':True}).encode()
 m.remote=valid
 token='github_pat_'+('a'*40)
 m.save_authorization(token);assert m.github_token()==token
 assert (m.ROOT/'github-token').stat().st_mode&0o777==0o600
 def fail(*a,**k):raise m.Failure('denied')
 m.remote=fail
 try:m.save_authorization('github_pat_'+('b'*40))
 except m.Failure:pass
 else:raise AssertionError('bad token accepted')
 assert m.github_token()==token
 for bad in ['','x\nAuthorization: bad','short','x'*256]:
  try:m.save_authorization(bad)
  except m.Failure:pass
  else:raise AssertionError('malformed token accepted')
 m.remote=real
 req=urllib.request.Request('https://api.github.com/repos/'+m.REPO+'/releases/assets/1',headers={'Authorization':'Bearer '+token})
 redirect=m.Redirect().redirect_request(req,None,302,'',{},'https://release-assets.githubusercontent.com/a')
 assert not redirect.has_header('Authorization')
 try:m.Redirect().redirect_request(req,None,302,'',{},'https://evil.example/a')
 except m.Failure:pass
 else:raise AssertionError('unsafe redirect')
 for u in ['https://api.github.com/repos/other/repo/releases/1','https://api.github.com/user']:
  try:m.remote(u,10)
  except m.Failure:pass
  else:raise AssertionError('untrusted API')
 calls=[]
 class Response:
  headers={};status=200
  def __enter__(self):return self
  def __exit__(self,*a):pass
  def read(self,n):return b'{}'
 class Opener:
  def open(self,req,timeout):calls.append(req);return Response()
 old=m.urllib.request.build_opener;m.urllib.request.build_opener=lambda *a:Opener()
 m.remote('https://api.github.com/repos/'+m.REPO+'/releases/latest',100)
 assert calls[-1].get_header('Authorization')=='Bearer '+token
 m.remote('https://release-assets.githubusercontent.com/a',100,asset=True)
 assert not calls[-1].has_header('Authorization')
 m.urllib.request.build_opener=old
 m.CFG={'role':'agent'}
 try:m.github_token()
 except m.Failure:pass
 else:raise AssertionError('agent may read GitHub token')
 m.agent_request=lambda path,body: {'path':path,**body}
 assert m.release('v0.12.0',node=True)=={'path':'release','version':'v0.12.0','arch':m.arch()}
print('PASS root-only authorization, failed replacement preservation, API repository scope, redirect stripping, no token on CDN, agent broker')
