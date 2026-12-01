#!/usr/bin/env python3
"""Install a node from the official community node repository; config never leaves this host."""
import hashlib,json,os,pathlib,platform,re,shutil,subprocess,sys,tarfile,urllib.request,urllib.parse
P=pathlib.Path
REPO='YJVIst/Astriva-node'
def require(ok,message):
 if not ok:raise RuntimeError(message)
def safe(url):
 u=urllib.parse.urlsplit(url)
 return u.scheme=='https' and u.hostname in ('api.github.com','github.com','release-assets.githubusercontent.com','objects.githubusercontent.com') and u.port in (None,443) and not u.username and not u.password
class Redirect(urllib.request.HTTPRedirectHandler):
 def redirect_request(self,req,fp,code,msg,headers,url):
  require(safe(url),'Untrusted download redirect');return super().redirect_request(req,fp,code,msg,headers,url)
def download(url,limit,path=None):
 require(safe(url),'Untrusted node repository URL')
 req=urllib.request.Request(url,headers={'User-Agent':'Astriva-Node-Installer','Accept':'application/vnd.github+json' if urllib.parse.urlsplit(url).hostname=='api.github.com' else 'application/octet-stream'})
 with urllib.request.build_opener(Redirect()).open(req,timeout=60) as r:
  require(int(r.headers.get('Content-Length','0'))<=limit,'Download exceeds limit')
  if path:
   total=0
   with path.open('xb') as out:
    while chunk:=r.read(1024*1024):
     total+=len(chunk);require(total<=limit,'Download exceeds limit');out.write(chunk)
  else:
   data=r.read(limit+1);require(len(data)<=limit,'Download exceeds limit');return data

def digest(p):
 h=hashlib.sha256()
 with p.open('rb') as f:
  while b:=f.read(1024*1024):h.update(b)
 return h.hexdigest()
def extract(archive,dest):
 total=0;seen=set()
 with tarfile.open(archive,'r:gz') as t:
  for m in t:
   rel=pathlib.PurePosixPath(m.name)
   require(not rel.is_absolute() and '..' not in rel.parts and (m.isfile() or m.isdir()) and m.name not in seen,'Unsafe archive')
   seen.add(m.name);total+=m.size;require(total<=1024**3 and len(seen)<=20000,'Archive exceeds limit')
   p=dest.joinpath(*rel.parts);require(p.resolve().is_relative_to(dest.resolve()),'Unsafe archive path')
   if m.isdir():p.mkdir(parents=True,exist_ok=True,mode=0o700)
   else:
    p.parent.mkdir(parents=True,exist_ok=True,mode=0o700)
    with p.open('xb') as f:shutil.copyfileobj(t.extractfile(m),f)
    p.chmod(0o700 if m.mode&0o111 else 0o600)
def main():
 require(os.geteuid()==0,'Run as root')
 arch={'x86_64':'amd64','aarch64':'arm64','arm64':'arm64'}.get(platform.machine());require(arch,'Unsupported architecture')
 c=json.loads(P('config.json').read_text());u=urllib.parse.urlsplit(c['controller'])
 require(u.scheme=='https' and u.path in ('','/') and not u.username and not u.password and not u.query and not u.fragment,'Invalid controller URL')
 class NoRedirect(urllib.request.HTTPRedirectHandler):
  def redirect_request(self,*args):return None
 req=urllib.request.Request(c['controller'].rstrip('/')+'/api/agent/release',data=json.dumps({'arch':arch,'version':''}).encode(),headers={'Authorization':'Bearer '+c['token'],'Content-Type':'application/json','User-Agent':'Astriva-Node-Installer/1'})
 with urllib.request.build_opener(NoRedirect()).open(req,timeout=180) as response:
  data=response.read(1024*1024+1);require(len(data)<=1024*1024,'Release metadata exceeds limit');r=json.loads(data)
 tag=r['version'];require(re.fullmatch(r'v\d+\.\d+\.\d+',tag),'Invalid release')
 assets=r['assets'];name=f'astriva-community-node-{tag}-linux-{arch}.tar.gz'
 require(name in assets and 'SHA256SUMS' in assets,'Node release is incomplete')
 sums=download(assets['SHA256SUMS']['browser_download_url'],65536).decode()
 expected=[l.split()[0] for l in sums.splitlines() if len(l.split())==2 and l.split()[1]==name]
 require(len(expected)==1 and re.fullmatch('[a-f0-9]{64}',expected[0]) and assets[name].get('digest')=='sha256:'+expected[0],'Invalid release checksum')
 archive=P('node.tar.gz');download(assets[name]['browser_download_url'],512*1024**2,archive);require(digest(archive)==expected[0],'Node checksum mismatch')
 extract(archive,P('unpacked'));root=P('unpacked/Astriva-node');m=json.loads((root/'release.json').read_text());require(m['version']==tag and m['arch']==arch,'Node manifest mismatch')
 actual={str(p.relative_to(root)) for p in root.rglob('*') if p.is_file() and p.name!='release.json'}
 require(actual==set(m['files']),'Unlisted node files')
 for name,h in m['files'].items():
  p=root/name;require(p.resolve().is_relative_to(root.resolve()) and p.is_file() and digest(p)==h,'Node file checksum mismatch')
 components=json.loads((root/'components.json').read_text())
 require(components.get('version')==tag and components.get('repository')==REPO and components.get('edition')=='community','Node component manifest mismatch')
 for name,key in [('astriva-agent','agent'),('sing-box','core'),('xray','xray')]:
  candidate=root/'releases'/(name+'-linux-'+arch)
  output=subprocess.check_output([str(candidate),'--version' if name=='astriva-agent' else 'version'],timeout=15).decode()
  match=re.search(r'\d+\.\d+\.\d+(?:-(?:astriva|yjunit)\.\d+)?',output)
  require(match and match.group()==components.get(key),'Node binary version mismatch')
  installed=P('/usr/local/lib/astriva-agent')/name
  if installed.is_file():
   current=subprocess.check_output([str(installed),'--version' if name=='astriva-agent' else 'version'],timeout=15).decode()
   old=re.search(r'\d+\.\d+\.\d+(?:-(?:astriva|yjunit)\.\d+)?',current)
   require(old and tuple(map(int,re.findall(r'\d+',match.group())))>=tuple(map(int,re.findall(r'\d+',old.group()))),'Refusing node component downgrade')
 stage=P('install');stage.mkdir(mode=0o700)
 for source,dest in [(root/'releases'/(name+'-linux-'+arch),name) for name in ('astriva-agent','sing-box','xray')]+[(root/'deploy'/name,name) for name in ('install-agent.sh','astriva-agent.service','maintenance.py','configure-maintenance.py','tune-network.py','uninstall-agent.py')]:
  shutil.copy2(source,stage/dest)
 shutil.copy2('config.json',stage/'config.json');(stage/'config.json').chmod(0o600)
 (stage/'SHA256SUMS').write_text(''.join(digest(p)+'  '+p.name+'\n' for p in sorted(stage.iterdir()) if p.is_file()))
 subprocess.run(['sh','install-agent.sh'],cwd=stage,check=True)
if __name__=='__main__':
 try:main()
 except Exception:
  print('Astriva 节点安装未完成，请检查接入令牌和仓库网络连接；可重新执行接入命令。',file=sys.stderr);sys.exit(1)
