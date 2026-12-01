#!/usr/bin/env python3
"""Real PTY input and child processes; no host service or database mutation."""
import errno, importlib.util, io, json, os, pathlib, pty, select, signal
import socket, subprocess, sys, tempfile, time
from unittest import mock

repo = pathlib.Path(__file__).resolve().parent.parent
def module(name, filename):
    spec = importlib.util.spec_from_file_location(name, repo/'deploy'/filename)
    m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m); return m
m = module('installer', 'install.py')
d = module('directory', 'install-directory.py')

def interact(code, steps, forbidden=()):
    pid, fd = pty.fork()
    if pid == 0:
        os.execve(sys.executable, [sys.executable, '-c', "exec(bytes.fromhex('"+code.encode().hex()+"').decode('utf-8'))", str(repo/'deploy/install.py')],
                  {**os.environ, 'LC_ALL':'C', 'PYTHONUTF8':'0', 'PYTHONIOENCODING':'utf-8'})
    output = b''; pending = b''; index = 0; status = None
    try:
        end = time.monotonic()+20
        while time.monotonic() < end:
            if select.select([fd], [], [], .1)[0]:
                try: data = os.read(fd, 65536)
                except OSError as e:
                    if e.errno != errno.EIO: raise
                    break
                if not data: break
                output += data; pending += data
                if index < len(steps) and steps[index][0].encode() in pending:
                    chunks=steps[index][1];chunks=[chunks] if isinstance(chunks,bytes) else chunks
                    for chunk in chunks: os.write(fd,chunk);time.sleep(.01)
                    pending=b'';index+=1
            found,status=os.waitpid(pid,os.WNOHANG)
            if found:pid=0;break
        else:raise AssertionError('PTY timed out')
        if pid:_,status=os.waitpid(pid,0);pid=0
        assert os.waitstatus_to_exitcode(status)==0,output.decode(errors='backslashreplace')
        assert index==len(steps) and b'ENCODING_OK' in output,output
        assert all(value not in output for value in forbidden),'Secret echoed'
        return output
    finally:
        os.close(fd)
        if pid:os.kill(pid,signal.SIGKILL);os.waitpid(pid,0)

prefix="""
import importlib.util,sys,termios,os,json,pathlib,types
spec=importlib.util.spec_from_file_location('installer',sys.argv[1]);m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m)
"""
with tempfile.TemporaryDirectory(prefix='astriva-encoding-') as tmp:
    root=pathlib.Path(tmp)
    with socket.socket() as sock:sock.bind(('127.0.0.1',0));port=sock.getsockname()[1]
    password='  密码-UTF8-preserved-2026  '
    bad=b'A'*18+b'\xe3('
    child=prefix+f"""
root=pathlib.Path({str(root)!r});m.STATE=root/'state.json';m.ENV=root/'missing.env';m.BIN=root/'missing-bin'
a=types.SimpleNamespace(mode=None,site_name=None,admin_email=None,password_file=None,domain=None,port={port},host=None)
s=m.settings(a);assert s['site']=='果冻加速' and s['email']=='admin@example.test' and s['password']=={password!r}
before=m.STATE.read_bytes();assert m.settings(a)==s and m.STATE.read_bytes()==before
assert m.STATE.stat().st_mode&0o777==0o600
print('ENCODING_OK',flush=True)
"""
    # Both an invalid mailbox line and an invalid password are rejected, then
    # retried. Valid UTF-8 split across writes and password spaces stay intact.
    name='果冻加速'.encode()
    steps=[('请选择 [2]：',b'2\n'),('站点名称 [Astriva]：',[name[:2],name[2:]+b'\n']),
           ('管理员登录账户（邮箱地址）：',bad+b'\n'),('管理员登录账户（邮箱地址）：',b'admin@example.test\n'),
           ('管理员密码（12–128 字节）：',bad+b'\n'),('管理员密码（12–128 字节）：',password.encode()+b'\n'),
           ('再次输入管理员密码：',password.encode()+b'\n'),('面板域名（已解析到本机，不含 https://）：',b'panel.example.test\n')]
    out=interact(child,steps,[password.encode()]);assert out.count('输入编码无效'.encode())==2
    assert out.count(bad)==1,'Invalid secret line was echoed'
    print('PASS real HTTPS-menu PTY: invalid UTF-8 email/password retry, split Chinese input, exact password, saved state and resume')
    for name,byte,exception in [('interrupt',b'\x03','KeyboardInterrupt'),('EOF',b'\x04','RuntimeError')]:
        child=prefix+f"""
with open('/dev/tty','rb',buffering=0) as f:
 before=termios.tcgetattr(f.fileno())
 try:m.prompt('安全密码',secret=True)
 except {exception}:pass
 else:raise AssertionError('Expected interruption')
 assert termios.tcgetattr(f.fileno())==before
print('ENCODING_OK',flush=True)
"""
        interact(child,[('安全密码：',byte)])
    print('PASS Ctrl-C and EOF restore terminal echo and stop safely')
    commands=[sys.executable,'-c',"import os;os.write(1,b'A'*18+b'\\xe3(');os.write(2,b'\\xff warning')"]
    m.LOG=io.StringIO();assert m.run(commands).returncode==0
    assert '\\xe3(' in m.LOG.getvalue() and '\\xff warning' in m.LOG.getvalue()
    d.LOG=root/'directory.log';assert '\\xe3(' in d.run(commands)
    assert '\\xff warning' in d.LOG.read_text(encoding='utf-8')
    for run in [m.run,d.run]:
        try:run(commands[:-1]+[commands[-1]+';raise SystemExit(7)'])
        except RuntimeError as e:assert '失败' in str(e)
        else:raise AssertionError('Failure was ignored')
    print('PASS arbitrary stdout/stderr bytes do not crash decoding; failed exit codes still stop both installers')
    supplied={**os.environ,'LC_ALL':'zh_CN.GBK','PGCLIENTENCODING':'LATIN1','SECRET_FIXTURE':'private'}
    child="import os,sys,json;data=sys.stdin.buffer.read();print(json.dumps([data.hex(),os.environ['LC_ALL'],os.environ['PGCLIENTENCODING']]))"
    reply=m.run([sys.executable,'-c',child],data=password,env=supplied)
    assert json.loads(reply.stdout)==[password.encode().hex(),'C','UTF8'] and supplied['LC_ALL']=='zh_CN.GBK'
    assert password not in m.LOG.getvalue() and 'private' not in m.LOG.getvalue()
    invalid=root/'credentials.txt';invalid.write_bytes(bad);before=invalid.read_bytes()
    try:m.read_utf8(invalid)
    except RuntimeError as e:assert str(invalid) in str(e) and 'UTF-8' in str(e)
    else:raise AssertionError('Invalid credentials silently changed')
    assert invalid.read_bytes()==before
    invalid.write_bytes(b'\xef\xbb\xbf'+password.encode());assert m.read_utf8(invalid)==password
    print('PASS strict input bytes, UTF-8 PostgreSQL client encoding, unchanged caller environment and explicit invalid-file diagnostics')
    conf=root/'site.conf';conf.write_bytes(b'# \xe3( legacy comment\nserver { server_name panel.example.test; root /srv/test; listen 443 ssl; }')
    before=conf.read_bytes()
    with mock.patch.object(pathlib.Path,'glob',return_value=iter([conf])):
        assert d.inferred_site(pathlib.Path('/srv/test'))==('panel.example.test','https')
    assert conf.read_bytes()==before
    print('PASS read-only Baota site inference tolerates non-UTF-8 comments without rewriting configuration')
