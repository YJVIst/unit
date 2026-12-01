#!/usr/bin/env python3
"""Create independent, native-architecture node packages with matching core sources."""
import argparse,hashlib,json,pathlib,shutil,tarfile,tempfile
P=pathlib.Path
FILES=('install-agent.sh','astriva-agent.service','maintenance.py','configure-maintenance.py','tune-network.py','uninstall-agent.py')
def main():
 p=argparse.ArgumentParser(description=__doc__);p.add_argument('--node-dir',type=P,required=True);p.add_argument('--arch',choices=['amd64','arm64'],required=True);p.add_argument('--output',type=P,required=True);a=p.parse_args()
 source=P(__file__).resolve().parent.parent;c=json.loads((source/'components.json').read_text());c.pop('controller',None);c.update(version='v'+c['agent'],repository='YJVIst/Astriva-node',node_repository_api=1)
 a.output.mkdir(parents=True,exist_ok=True)
 with tempfile.TemporaryDirectory(prefix='astriva-node-package-') as tmp:
  root=P(tmp)/'Astriva-node';(root/'releases').mkdir(parents=True);(root/'deploy').mkdir()
  for name in ('astriva-agent','sing-box','xray'):
   f=name+'-linux-'+a.arch;shutil.copy2(a.node_dir/f,root/'releases'/f);(root/'releases'/f).chmod(0o755)
  shutil.copy2(root/'releases'/('astriva-agent-linux-'+a.arch),root/'releases'/('yjunit-agent-linux-'+a.arch)) # legacy updater bridge
  for name in ('sing-box-source.tar.gz','sing-box-LICENSE','sing-box-build.json','xray-source.tar.gz','xray-LICENSE','xray-build.json'):shutil.copy2(a.node_dir/name,root/'releases'/name)
  for name in FILES:shutil.copy2(source/'deploy'/name,root/'deploy'/name)
  for name in ('LICENSE','NOTICE'):shutil.copy2(source/name,root/name)
  (root/'components.json').write_text(json.dumps(c,indent=2)+'\n')
  (root/'README.md').write_text('Astriva Node\n===========\n\n在主控的服务器管理中添加服务器，并在节点机器以 root 执行生成的短期接入命令。\n支持 amd64 / arm64 的 systemd Linux；无须提供 SSH 凭据。\n安装目录：/usr/local/lib/astriva-agent，配置：/etc/astriva-agent，数据：/var/lib/astriva-agent。\n更新由主控创建任务，被控从 YJVIst/Astriva-node 下载并校验。\n运维命令：astriva --help；支持 status、log（兼容 logs）、core start、core stop、core uninstall --confirm。整机退役使用 astriva uninstall --confirm，将删除本机节点凭据、数据和被控服务。\n对应 sing-box 和 Xray 源码、许可和构建元数据随包提供。\n')
  files={str(f.relative_to(root)):hashlib.sha256(f.read_bytes()).hexdigest() for f in sorted(root.rglob('*')) if f.is_file()}
  (root/'release.json').write_text(json.dumps({'version':c['version'],'arch':a.arch,'files':files},indent=2)+'\n')
  dest=a.output/f"astriva-community-node-{c['version']}-linux-{a.arch}.tar.gz"
  with tarfile.open(dest,'w:gz') as t:t.add(root,arcname='Astriva-node')
  (a.output/'components.json').write_text(json.dumps(c,indent=2)+'\n');print(dest)
if __name__=='__main__':main()
