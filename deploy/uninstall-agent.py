#!/usr/bin/env python3
"""Remove a standard node installation, locally or for a panel retirement ticket."""
import contextlib
import errno
import fcntl
import grp
import json
import os
from pathlib import Path
import pwd
import re
import shlex
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import urllib.parse
import urllib.request

CONFIG = Path('/etc/astriva-agent')
LIB = Path('/usr/local/lib/astriva-agent')
DATA = Path('/var/lib/astriva-agent')
MAINT = Path('/var/lib/astriva-agent-maintenance')
TOOLS = Path('/usr/local/lib/astriva-maintenance')  # May also contain the controller.
HELPER = TOOLS / 'uninstall-agent.py'
WORKER = TOOLS / 'agent.py'
PENDING = TOOLS / '.node-uninstall-pending'
SHORTCUT = Path('/usr/local/bin/astriva')
PROGRAM = LIB / 'astriva-agent'
UNITS = [Path('/etc/systemd/system') / name for name in
         ('astriva-agent-updater.service', 'astriva-agent.service')]
TREES = (DATA, MAINT, CONFIG, LIB)
ACCOUNT = 'astriva-agent'


def trusted(path, directory=False):
    """Check administrative files before reading them or removing their children."""
    for parent in path.parents:
        mode = parent.lstat()
        if not stat.S_ISDIR(mode.st_mode) or mode.st_uid != 0 or mode.st_mode & 0o022:
            raise RuntimeError(f'安装父目录权限不安全：{parent}')
    if os.path.lexists(path):
        info = path.lstat()
        kind = stat.S_ISDIR if directory else stat.S_ISREG
        if not kind(info.st_mode) or info.st_uid != 0 or info.st_mode & 0o022:
            raise RuntimeError(f'不是受管的安装路径：{path}')


def guard_mounts():
    # rmtree skips symlinks, but would descend into a bind-mounted directory.
    with open('/proc/self/mountinfo') as mounts:
        for line in mounts:
            field = line.split()[4]
            path = Path(re.sub(r'\\([0-7]{3})', lambda m: chr(int(m[1], 8)), field))
            if any(path == root or root in path.parents for root in TREES):
                raise RuntimeError(f'卸载目录内存在挂载点，请先卸载该挂载：{path}')


def validate(resuming):
    for path in (MAINT, LIB, CONFIG, TOOLS):
        trusted(path, directory=True)
    # The service user owns DATA. Its parent and the directory type still matter.
    trusted(DATA.parent, directory=True)
    if os.path.lexists(DATA) and not stat.S_ISDIR(DATA.lstat().st_mode):
        raise RuntimeError(f'节点数据目录类型异常：{DATA}')
    guard_mounts()
    if SHORTCUT.is_symlink() and SHORTCUT.readlink() == PROGRAM:
        trusted(SHORTCUT.parent, directory=True)
    for path in (CONFIG/'managed-by-astriva', CONFIG/'maintenance.json', CONFIG/'config.json',
                 CONFIG/'managed-service-account', WORKER, HELPER, *UNITS):
        if path.parent.exists():
            trusted(path)
    if not resuming and not (CONFIG/'managed-by-astriva').is_file():
        raise RuntimeError('没有找到标准 Astriva 节点安装标记')
    config = CONFIG / 'maintenance.json'
    if not resuming or config.exists():
        settings = json.loads(config.read_text())
        expected = dict(binary=str(PROGRAM), service='astriva-agent.service',
                        data=str(MAINT), agent_config=str(CONFIG/'config.json'))
        if settings.get('role', 'agent') != 'agent' or any(settings.get(k) != v for k, v in expected.items()):
            raise RuntimeError('检测到自定义安装，已取消自动卸载')
    agent_config = CONFIG / 'config.json'
    if not resuming or agent_config.exists():
        settings = json.loads(agent_config.read_text())
        defaults = dict(data_dir=DATA, core_path=LIB/'sing-box', xray_path=LIB/'xray')
        if any(settings.get(k, str(v)) != str(v) for k, v in defaults.items()):
            raise RuntimeError('检测到自定义数据或内核路径，已取消自动卸载')
    for unit in UNITS:
        if resuming and not unit.exists():
            continue
        commands = [shlex.split(line.partition('=')[2]) for line in unit.read_text().splitlines()
                    if line.strip().startswith('ExecStart=')]
        args = commands[0] if len(commands) == 1 else []
        if unit.name == 'astriva-agent.service':
            matches = args[:1] == [str(PROGRAM)]
        else:
            matches = args[:1] == [str(WORKER)] or (
                len(args) >= 2 and args[1] == str(WORKER)
                and re.fullmatch(r'python(?:3(?:\.\d+)?)?', Path(args[0]).name))
        if not matches:
            raise RuntimeError(f'服务属于其他安装：{unit}')


def lock_directory(stack, directory):
    fd = os.open(directory, os.O_DIRECTORY | os.O_NOFOLLOW)
    stack.callback(os.close, fd)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        raise RuntimeError('节点正在更新或执行其他运维命令，请稍后重试') from None
    return fd


def save_checkpoint(identity, tools_fd):
    # Allow the local command to resume after service files or config are gone.
    # No access tokens or server addresses belong in this record.
    with tempfile.NamedTemporaryFile(mode='w', dir=TOOLS, delete=False) as tmp:
        path = Path(tmp.name)
        try:
            tmp.write(identity + '\n')
            tmp.flush()
            os.fsync(tmp.fileno())
            path.replace(PENDING)
            os.fsync(tools_fd)
        finally:
            path.unlink(missing_ok=True)


def remove_account(identity):
    # Empty markers from older releases do not prove who created an OS account.
    if identity == '-':
        return
    uid, gid = map(int, identity.split(':'))
    try:
        user = pwd.getpwnam(ACCOUNT)
    except KeyError:
        user = None
    try:
        group = grp.getgrnam(ACCOUNT)
    except KeyError:
        group = None
    if user is None and group is None:
        return
    shared = (group is None or gid != group.gr_gid or any(n != ACCOUNT for n in group.gr_mem)
              or any(p.pw_gid == gid and p.pw_name != ACCOUNT for p in pwd.getpwall())
              or any(ACCOUNT in g.gr_mem and g.gr_gid != gid for g in grp.getgrall()))
    if user:
        shared |= ((uid, gid) != (user.pw_uid, user.pw_gid) or user.pw_dir != str(DATA)
                   or Path(user.pw_shell).name != 'nologin')
    if shared:
        print('系统服务账户或用户组已被其他配置使用，已保留。', file=sys.stderr)
        return
    if user:
        subprocess.run(['userdel', ACCOUNT], check=True)
    # Some distributions remove the private primary group with the user.
    try:
        group = grp.getgrnam(ACCOUNT)
    except KeyError:
        return
    if group.gr_gid == gid:
        subprocess.run(['groupdel', ACCOUNT], check=True)


def clean(identity, local):
    units = [u for u in UNITS if u.exists()]
    for unit in units:
        subprocess.run(['systemctl', 'disable', '--now', unit.name], check=True)
    for unit in units:
        state = subprocess.check_output(['systemctl', 'show', '-p', 'ActiveState', '--value',
                                         unit.name], text=True).strip()
        if state not in ('inactive', 'failed'):
            raise RuntimeError(f'服务尚未停止：{unit.name}')
    guard_mounts()
    # Keep the binary, its shortcut and the checkpoint available during cleanup.
    remove_account(identity)
    for unit in units:
        unit.unlink()
    subprocess.run(['systemctl', 'daemon-reload'], check=True)
    for directory in TREES:
        if directory == MAINT and not local:
            continue  # Await the panel's retirement receipt.
        if directory.exists():
            shutil.rmtree(directory)
    WORKER.unlink(missing_ok=True)
    if SHORTCUT.is_symlink() and SHORTCUT.readlink() == PROGRAM:
        SHORTCUT.unlink()


def report(config, job, state, message):
    url = urllib.parse.urlsplit(config['controller'])
    if url.scheme != 'https' or url.path not in ('', '/') or url.username or url.password or url.query or url.fragment:
        raise RuntimeError('Invalid controller')
    request = urllib.request.Request(config['controller'].rstrip('/')+'/api/agent/retirement/'+job,
        data=json.dumps(dict(state=state, message=message)).encode(),
        headers={'Authorization':'Bearer '+config['token'], 'Content-Type':'application/json'})
    class NoRedirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, *args):
            return None
    with urllib.request.build_opener(NoRedirect()).open(request, timeout=12) as response:
        response.read(4096)


def main():
    args = sys.argv[1:]
    local = args == ['--local', '--confirm']
    if not local and not (len(args) == 1 and re.fullmatch(r'[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}', args[0])):
        raise RuntimeError('本机全部卸载需要 astriva uninstall --confirm')
    if os.geteuid() != 0:
        raise RuntimeError('请用 root 或 sudo 执行')
    if local and not any(os.path.lexists(p) for p in (*TREES, *UNITS, WORKER, HELPER, PENDING)) and not (
            SHORTCUT.is_symlink() and SHORTCUT.readlink() == PROGRAM):
        print('本机未安装 Astriva 节点。')
        return
    with contextlib.ExitStack() as locks:
        trusted(TOOLS, directory=True)
        tools_fd = lock_directory(locks, TOOLS)
        if os.path.lexists(CONFIG):
            trusted(CONFIG, directory=True)
            lock_directory(locks, CONFIG)  # Shared with local core commands and agent updates.
        trusted(PENDING)
        resuming = PENDING.exists()
        if resuming and not local:
            raise RuntimeError('本机完整卸载尚未结束')
        validate(resuming)
        account_file = PENDING if resuming else CONFIG/'managed-service-account'
        identity = account_file.read_text().strip() if account_file.exists() else '-'
        if identity != '-' and not re.fullmatch(r'[1-9]\d*:[1-9]\d*', identity):
            raise RuntimeError('节点服务账户标记无效')
        if local:
            if not resuming:
                save_checkpoint(identity, tools_fd)
        else:
            config = json.loads((CONFIG/'config.json').read_text())
            job = args[0]
            report(config, job, 'running', '正在停止并清理被控程序')
        try:
            clean(identity, local)
        except Exception:
            if not local:
                report(config, job, 'failed', '自动卸载未完成，请检查节点上的 astriva-retire 日志')
            raise
        if not local:
            for attempt in range(12):
                try:
                    report(config, job, 'succeeded', '被控程序、内核、配置与服务已清理')
                    break
                except Exception:
                    if attempt == 11:
                        raise RuntimeError('节点已清理，主控尚未收到卸载回执') from None
                    time.sleep(5)
            if MAINT.exists():
                shutil.rmtree(MAINT)
        HELPER.unlink(missing_ok=True)
        PENDING.unlink(missing_ok=True)
        try:
            TOOLS.rmdir()
        except OSError as error:
            if error.errno not in (errno.ENOTEMPTY, errno.EEXIST, errno.EBUSY):
                raise
    if local:
        print('本机 Astriva 节点已全部卸载。主控仍保留接入记录，如需撤销令牌，可在服务器管理中删除或执行故障切换。')


if __name__ == '__main__':
    try:
        main()
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        sys.exit(f'卸载未完成：{error}')
