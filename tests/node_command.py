"""Exercise the node's installed command name using a real compiled agent."""
import os
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

binary = Path(sys.argv[1]).resolve(strict=True)
with TemporaryDirectory() as directory:
    tmp = Path(directory)
    command = tmp / 'astriva'
    command.symlink_to(binary)
    journal = tmp / 'journalctl'
    journal.write_text('#!/bin/sh\nprintf "%s\\n" "$@"\n')
    journal.chmod(0o755)
    env = dict(os.environ, PATH=str(tmp) + ':' + os.defpath)

    def invoke(*args):
        return subprocess.check_output([command, *args], env=env, text=True, timeout=3)

    for args in [(), ('--config', str(tmp / 'missing-config')), ('--help',)]:
        assert 'Usage: astriva' in invoke(*args)
    assert invoke('log').splitlines() == ['--no-pager', '-u', 'astriva-agent.service', '-n', '100']
    for name in ('log', 'logs'):
        assert invoke(name, '-n', '3', '-f').splitlines() == [
            '--no-pager', '-u', 'astriva-agent.service', '-n', '3', '-f'
        ]
    assert '--confirm' in invoke('uninstall', '--help')
    denied = subprocess.run([command, 'uninstall'], env=env, text=True,
                            capture_output=True, timeout=3)
    assert denied.returncode != 0 and 'astriva uninstall --confirm' in denied.stderr
print('PASS uninstall confirmation, command name, help without daemon startup, log defaults, follow and legacy alias')
