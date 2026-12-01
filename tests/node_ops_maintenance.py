"""A locally paused node must not silently reinstall removed proxy binaries."""
import fcntl
import importlib.util
import json
import os
from pathlib import Path
import tempfile

path = Path(__file__).resolve().parents[1] / 'deploy' / 'maintenance.py'
spec = importlib.util.spec_from_file_location('maintenance', path)
worker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(worker)
with tempfile.TemporaryDirectory() as directory:
    root = Path(directory)
    worker.CFG = {'agent_config': str(root/'config.json'), 'binary': str(root/'astriva-agent')}
    worker.ROOT = root
    state = root/'agent-job.json'
    saved = {'state': 'succeeded', 'version': 'v0.13.13'}
    state.write_text(json.dumps(saved))
    calls = []
    worker.bundle = lambda *args, **kwargs: calls.append(args)
    worker.agent_recover(state, paused=True)
    assert not calls and json.loads(state.read_text()) == saved
    gate = worker.core_lock()
    other = os.open(root, os.O_RDONLY | os.O_DIRECTORY)
    try:
        try:
            fcntl.flock(other, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            pass
        else:
            raise AssertionError('directory lock does not serialize operations')
    finally:
        os.close(gate)
    fcntl.flock(other, fcntl.LOCK_EX | fcntl.LOCK_NB)
    os.close(other)
print('PASS paused recovery and shared operation lock')
