#!/usr/bin/env python3
"""Exercise installer /dev/tty prompts in a real controlling PTY, including no echo."""
import errno
import os
from pathlib import Path
import pty
import select
import signal
import sys
import time

repo = Path(__file__).resolve().parent.parent
child = """
import importlib.util,sys
spec=importlib.util.spec_from_file_location('installer',sys.argv[1])
m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m)
assert m.prompt('选择','2')=='1'
assert m.prompt('站点名称','Astriva')=='验证站点'
assert m.prompt('密码',secret=True)=='TTY-regression-secret'
assert m.prompt('默认项','default')=='default'
print('PTY_PROMPTS_OK',flush=True)
"""
pid, fd = pty.fork()
if pid == 0:
    os.execv(sys.executable, [sys.executable, '-c', child, str(repo / 'deploy/install.py')])
steps = [('选择 [2]：','1'),('站点名称 [Astriva]：','验证站点'),('密码：','TTY-regression-secret'),('默认项 [default]：','')]
output = b''
pending = b''
index = 0
status = None
try:
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        if select.select([fd], [], [], .2)[0]:
            try:
                data = os.read(fd, 65536)
            except OSError as error:
                if error.errno != errno.EIO:
                    raise
                break
            if not data:
                break
            output += data
            pending += data
            if index < len(steps) and steps[index][0].encode() in pending:
                os.write(fd, (steps[index][1] + '\n').encode())
                pending = b''
                index += 1
        found, status = os.waitpid(pid, os.WNOHANG)
        if found:
            pid = 0
            break
    else:
        raise AssertionError('TTY prompt timed out')
    if pid:
        _, status = os.waitpid(pid, 0)
        pid = 0
    assert os.waitstatus_to_exitcode(status) == 0, output.decode(errors='replace')
    assert index == len(steps) and b'PTY_PROMPTS_OK' in output
    assert b'TTY-regression-secret' not in output, 'Secret was echoed'
    print('PASS real /dev/tty input, Unicode/default handling and hidden password input')
finally:
    os.close(fd)
    if pid:
        os.kill(pid, signal.SIGKILL)
        os.waitpid(pid, 0)
