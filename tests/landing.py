#!/usr/bin/env python3
"""Homepage, auth-route and responsive checks against an isolated *_test database."""
import pathlib,sys,os,json,subprocess
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
try:
 start()
 f=root/'landing-fixture.json';f.write_text(json.dumps({'origin':origin,'email':email,'password':secret,'output':str(root)}));f.chmod(0o600)
 subprocess.run(['node',str(pathlib.Path(__file__).with_name('landing-browser.mjs')),str(f)],check=True)
 print('Landing artifacts:',root,flush=True)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
