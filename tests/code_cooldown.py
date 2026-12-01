#!/usr/bin/env python3
"""Registration send limit and shared countdown UI; isolated *_test database only."""
from pathlib import Path
fixture=Path(__file__).with_name('api.py').read_text()
exec(compile(fixture[:fixture.index('\ntry:\n')],str(Path(__file__).with_name('api.py')),'exec'))
try:
 start();a=Client();a.login(email,secret)
 cfg=a.call('/admin/security-settings')[0]
 a.call('/admin/security-settings','PUT',{'version':cfg['version'],'config':cfg['config']|{'email_verification':True,'email_whitelist':['example.test','mail.example.test'],'smtp_host':'127.0.0.1','smtp_port':1,'smtp_from':'noreply@example.test','invite_required':False,'image_captcha_enabled':False,'turnstile_enabled':False}})
 # Avoid straddling the existing backend's fixed-minute rate bucket in this check.
 if time.time()%60>58:time.sleep(61-time.time()%60)
 anon=Client();body={'email':'rate-check@example.test'}
 anon.call('/register/email-code','POST',body)
 before=sql("SELECT encode(code_hash,'hex') FROM email_codes WHERE email='rate-check@example.test'")
 anon.call('/register/email-code','POST',body,429)
 assert before==sql("SELECT encode(code_hash,'hex') FROM email_codes WHERE email='rate-check@example.test'")
 passed('registration endpoint rejects repeated send with 429 without replacing challenge')
 f=root/'code-cooldown-browser.json';f.write_text(json.dumps({'origin':origin,'output':str(root)}));f.chmod(0o600)
 subprocess.run(['node',str(Path(__file__).with_name('code-cooldown-browser.mjs')),str(f)],check=True)
 print('Artifacts:',root)
finally:
 if process and process.poll() is None:process.terminate();process.wait(timeout=10)
 log.close()
