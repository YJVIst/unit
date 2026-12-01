#!/usr/bin/env python3
"""Execute the real bootstrap with local HTTP fixtures; never installs services."""
import hashlib,json,os,pathlib,subprocess,tarfile,tempfile,sys
repo=pathlib.Path(__file__).resolve().parent.parent
assert os.geteuid()==0,'The bootstrap requires root; this test only executes a fixture installer'
with tempfile.TemporaryDirectory(prefix='astriva-bootstrap-') as tmp:
 root=pathlib.Path(tmp);(root/'bin').mkdir();(root/'stage').mkdir()
 bundle=root/'fixture/Astriva/deploy';bundle.mkdir(parents=True)
 (bundle/'install.py').write_text("import os,pathlib,sys\npathlib.Path(os.environ['BOOTSTRAP_MARKER']).write_text('installer reached')\nassert '--mode' in sys.argv\n")
 archive=root/'fixture.tar.gz'
 with tarfile.open(archive,'w:gz') as t:t.add(root/'fixture/Astriva',arcname='Astriva')
 sha=hashlib.sha256(archive.read_bytes()).hexdigest()
 curl=root/'bin/curl'
 curl.write_text('#!'+sys.executable+'\n'+'''import os,sys,json,pathlib,shutil,urllib.parse
a=sys.argv[1:];cfg=json.loads(pathlib.Path(os.environ['BOOTSTRAP_FIXTURE']).read_text());url=next(v for v in a if v.startswith('https://'));dest=pathlib.Path(a[a.index('-o')+1])
with open(cfg['calls'],'a') as f:f.write(url+'\\n')
if url.endswith('/releases/latest'):
 if cfg.get('http_error'):sys.exit(22)
 dest.write_text(json.dumps(cfg['release']))
elif url.endswith('/SHA256SUMS'):
 tag=url.split('/')[-2];dest.write_text(('0'*64 if cfg.get('bad_hash') else cfg['sha'])+'  astriva-'+tag+'-linux-amd64.tar.gz\\n')
elif url.endswith('.tar.gz'):shutil.copyfile(cfg['archive'],dest)
else:raise SystemExit('Unexpected fixture URL')
''');curl.chmod(0o755)
 def case(name,release=None,pin=None,ok=True,**changes):
  marker=root/(name+'.marker');calls=root/(name+'.calls');cfg=root/(name+'.json')
  cfg.write_text(json.dumps({'release':release or {'tag_name':'v0.17.1','draft':False,'prerelease':False},'calls':str(calls),'archive':str(archive),'sha':sha,**changes}))
  env={**os.environ,'PATH':str(root/'bin')+':'+os.environ['PATH'],'TMPDIR':str(root/'stage'),'BOOTSTRAP_FIXTURE':str(cfg),'BOOTSTRAP_MARKER':str(marker)};env.pop('ASTRIVA_VERSION',None)
  if pin is not None:env['ASTRIVA_VERSION']=pin
  p=subprocess.run(['bash','-c','bash <(cat "$1") --mode panel','fixture',str(repo/'install.sh')],env=env,capture_output=True,timeout=20)
  assert (p.returncode==0)==ok,(name,p.stdout,p.stderr)
  assert marker.exists()==ok and not list((root/'stage').iterdir()),name
  return calls.read_text() if calls.exists() else ''
 calls=case('latest');assert '/releases/latest' in calls and '/v0.17.1/' in calls and 'v0.12.0' not in calls
 calls=case('pinned',pin='v0.16.0');assert '/releases/latest' not in calls and '/v0.16.0/' in calls
 for name,release in [('draft',{'tag_name':'v0.17.1','draft':True,'prerelease':False}),('prerelease',{'tag_name':'v0.17.1','draft':False,'prerelease':True}),('bad-tag',{'tag_name':'v0.17.1; echo unsafe','draft':False,'prerelease':False}),('missing',{'message':'Not Found'})]:
  calls=case(name,release=release,ok=False);assert calls.count('\n')==1
 assert case('private',ok=False,http_error=True).count('\n')==1
 case('tamper',ok=False,bad_hash=True)
 assert not case('invalid-pin',pin='../bad',ok=False)
 print('PASS real process-substitution bootstrap: latest stable, explicit pin, private/API failure, malformed release and checksum failure; temporary files cleaned')
