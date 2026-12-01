"""Isolated TLS reverse proxy for loopback integration/load tests; never edits system nginx."""
import contextlib,pathlib,subprocess,socket,time,ssl,os
@contextlib.contextmanager
def proxy(root,upstream):
 root=pathlib.Path(root);r=root/'tls-proxy';r.mkdir();r.chmod(0o700)
 key=r/'key.pem';cert=r/'cert.pem'
 subprocess.run(['openssl','req','-x509','-newkey','rsa:2048','-nodes','-days','1','-subj','/CN=localhost','-addext','subjectAltName=IP:127.0.0.1,DNS:localhost','-keyout',str(key),'-out',str(cert)],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
 with socket.socket() as s:s.bind(('127.0.0.1',0));port=s.getsockname()[1]
 cfg=r/'nginx.conf';cfg.write_text(f'''worker_processes 2;
error_log {r}/error.log warn;
pid {r}/nginx.pid;
events {{worker_connections 8192;}}
http {{access_log off; server {{listen 127.0.0.1:{port} ssl; ssl_certificate {cert}; ssl_certificate_key {key}; ssl_protocols TLSv1.2 TLSv1.3;
location / {{proxy_pass {upstream}; proxy_http_version 1.1; proxy_set_header Upgrade $http_upgrade; proxy_set_header Connection "upgrade"; proxy_set_header Host $host; proxy_buffering off; proxy_read_timeout 75s; client_max_body_size 512k;}}
}}}}
''')
 log=(r/'process.log').open('w');p=subprocess.Popen(['nginx','-c',str(cfg),'-p',str(r),'-g','daemon off;'],stdout=log,stderr=log)
 try:
  for _ in range(100):
   if p.poll() is not None:raise RuntimeError('test proxy failed: '+(r/'process.log').read_text())
   try:
    with socket.create_connection(('127.0.0.1',port),timeout=.1):break
   except OSError:time.sleep(.05)
  else:raise RuntimeError('test proxy did not listen')
  yield f'https://127.0.0.1:{port}',ssl.create_default_context(cafile=str(cert))
 finally:
  p.terminate();p.wait(timeout=10);log.close()
