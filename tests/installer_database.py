#!/usr/bin/env python3
"""Installer stdin -> real Rust init-admin -> PostgreSQL -> HTTP login (_test only)."""
import importlib.util
from pathlib import Path
spec=importlib.util.spec_from_file_location('installer',Path(__file__).resolve().parent.parent/'deploy/install.py')
installer=importlib.util.module_from_spec(spec);spec.loader.exec_module(installer)
fixture_password='  安装验证-UTF8-password-2026  '
fixture=Path(__file__).with_name('api.py').read_text()
prefix=fixture[:fixture.index('\ntry:\n')]
assert prefix.count("subprocess.run([binary,'init-admin'")==2
prefix=prefix.replace("subprocess.run([binary,'init-admin'","installer.run_process([binary,'init-admin'")
prefix=prefix.replace("b'Installer-test-password-2026\\n'","fixture_password.encode('utf-8')+b'\\n'")
prefix=prefix.replace("'--site-name','Astriva'","'--site-name','果冻加速'")
exec(compile(prefix,str(Path(__file__).with_name('api.py')),'exec'))
try:
 assert secret==fixture_password
 start();client=Client();client.login(email,fixture_password)
 assert client.call('/me')[0]['user']['role']=='admin'
 assert client.call('/public')[0]['site_name']=='果冻加速'
 before=credentials.read_bytes()
 p=installer.run_process([binary,'init-admin','--email',email,'--password-stdin','--credentials',str(credentials)],input='replacement-password-2026\n',env=env,capture_output=True)
 assert p.returncode!=0 and credentials.read_bytes()==before
 Client().login(email,fixture_password)
 assert credentials.stat().st_mode&0o777==0o600
 print('PASS real installer process wrapper, UTF-8 Chinese site/password, exact password spaces, PostgreSQL bootstrap, HTTP admin login and credential-preserving rerun')
 print('Artifacts:',root)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=15)
 log.close()
