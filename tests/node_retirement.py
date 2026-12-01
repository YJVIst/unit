#!/usr/bin/env python3
"""Check both cleanup entry points without touching host services or accounts."""
from contextlib import ExitStack
import importlib.util
import json
import os
from pathlib import Path
import sys
import tempfile
from unittest.mock import patch

source = Path(__file__).resolve().parents[1]
base = Path(os.environ.get('ASTRIVA_RETIREMENT_TEST_ROOT', Path.home()/'.cache/astriva-retirement-test'))
base.mkdir(parents=True, exist_ok=True, mode=0o700)


def exercise(root, local):
    spec = importlib.util.spec_from_file_location('uninstaller', source/'deploy/uninstall-agent.py')
    u = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(u)

    def sandbox(path):
        return root / path.relative_to('/')

    # Rebase every fixed administrative path, including shared directories.
    for name, value in list(vars(u).items()):
        if isinstance(value, Path):
            setattr(u, name, sandbox(value))
    u.TREES = tuple(map(sandbox, u.TREES))
    u.UNITS = list(map(sandbox, u.UNITS))
    for path in (*u.TREES, u.TOOLS, u.UNITS[0].parent, u.SHORTCUT.parent):
        path.mkdir(parents=True, exist_ok=True, mode=0o700)
    (u.CONFIG/'managed-by-astriva').touch()
    (u.CONFIG/'config.json').write_text(json.dumps({'controller':'https://example.test', 'token':'fixture'}))
    (u.CONFIG/'maintenance.json').write_text(json.dumps(dict(binary=str(u.PROGRAM), service='astriva-agent.service',
                                                            data=str(u.MAINT), agent_config=str(u.CONFIG/'config.json'))))
    u.PROGRAM.touch()
    u.HELPER.touch()
    u.WORKER.touch()
    u.SHORTCUT.symlink_to(u.PROGRAM)
    neighbour = root/'other-agent'
    neighbour.mkdir()
    sentinel = neighbour/'data'
    sentinel.write_text('keep')
    (u.DATA/'foreign').symlink_to(neighbour, target_is_directory=True)
    controller = u.TOOLS/'controller.py'
    controller.write_text('keep')
    for unit in u.UNITS:
        unit.symlink_to(sentinel)
        try:
            u.trusted(unit)
        except RuntimeError:
            pass
        else:
            raise AssertionError('foreign unit symlink accepted')
        unit.unlink()
        program = u.WORKER if 'updater' in unit.name else u.PROGRAM
        unit.write_text('ExecStart=' + str(program))

    states = []
    args = ['--local', '--confirm'] if local else ['00000000-0000-4000-8000-000000000001']
    with ExitStack() as stack:
        stack.enter_context(patch.object(sys, 'argv', ['uninstaller', *args]))
        calls = stack.enter_context(patch.object(u.subprocess, 'run'))
        stack.enter_context(patch.object(u.subprocess, 'check_output', return_value='inactive\n'))
        stack.enter_context(patch.object(u, 'report', lambda config, job, state, message: states.append(state)))
        if local:
            original = u.shutil.rmtree

            def interrupt(path):
                if path == u.LIB:
                    raise OSError('test interruption')
                return original(path)
            with patch.object(u.shutil, 'rmtree', interrupt):
                try:
                    u.main()
                except OSError as error:
                    assert str(error) == 'test interruption'
                else:
                    raise AssertionError('expected interruption')
            assert not u.CONFIG.exists() and u.PENDING.read_text().strip() == '-'
            assert u.PROGRAM.exists() and u.SHORTCUT.is_symlink()
        u.main()
    assert all(call.args[0][0] == 'systemctl' and call.args[0][-1] in
               ('astriva-agent.service', 'astriva-agent-updater.service', 'daemon-reload')
               for call in calls.call_args_list)
    assert states == ([] if local else ['running', 'succeeded'])
    assert not any(os.path.lexists(path) for path in (*u.TREES, *u.UNITS, u.SHORTCUT, u.HELPER, u.WORKER, u.PENDING))
    assert controller.read_text() == 'keep' and sentinel.read_text() == 'keep'


for local in (False, True):
    with tempfile.TemporaryDirectory(dir=base) as directory:
        exercise(Path(directory), local)
print('PASS remote receipt, local offline resume, owned paths, symlink refusal and shared controller isolation')
