"""Isolated browser checks for server cards; no real node is contacted."""
import pathlib
fixture=pathlib.Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(pathlib.Path(__file__).with_name('api.py')),'exec'))
try:
 start();f=root/'browser.json';f.write_text(json.dumps(dict(origin=origin,email=email,password=secret,output=str(root),ui_dist=env.get('ASTRIVA_UI_DIST',''))));f.chmod(0o600)
 subprocess.run(['node',str(pathlib.Path(__file__).with_name('server-cards-browser.mjs')),str(f)],check=True)
 print('Artifacts:',root)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
