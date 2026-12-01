use anyhow::{Context, Result, ensure};
use astriva_protocol::AgentConfig;
use clap::Subcommand;
use std::{
    fs::{self, File},
    io::ErrorKind,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

const CONFIG: &str = "/etc/astriva-agent/config.json";
const UNIT: &str = "astriva-agent.service";
const PROGRAMS: &str = "/usr/local/lib/astriva-agent";

#[derive(Subcommand)]
pub enum Operation {
    /// Show service state, child processes and local core policy.
    Status,
    /// View the agent and core service journal.
    #[command(name = "log", visible_alias = "logs")]
    Logs {
        #[arg(short = 'n', long, default_value_t = 100)]
        lines: u16,
        #[arg(short, long)]
        follow: bool,
    },
    /// Uninstall the complete local node, its updater, proxy cores and data.
    Uninstall {
        /// Confirm the removal of local credentials and pending traffic reports.
        #[arg(long)]
        confirm: bool,
    },
    /// Manage the proxy cores on this node.
    Core {
        #[command(subcommand)]
        action: CoreAction,
    },
}
#[derive(Subcommand)]
pub enum CoreAction {
    /// Resume cores assigned by the controller.
    Start,
    /// Persistently pause all proxy cores and continue agent reporting.
    Stop,
    /// Remove the three managed proxy executables after stopping them.
    Uninstall {
        #[arg(long)]
        confirm: bool,
    },
}
fn flag(config: &Path) -> PathBuf {
    config.with_file_name("proxy-cores.disabled")
}
pub fn paused(config: &Path) -> Result<bool> {
    Ok(flag(config).try_exists()?)
}
fn ctl(action: &str) -> Result<()> {
    ensure!(
        Command::new("systemctl")
            .args([action, UNIT])
            .status()?
            .success(),
        "systemctl {action} {UNIT} 执行失败"
    );
    Ok(())
}
fn set_pause(config: &Path) -> Result<()> {
    File::create(flag(config))?.sync_all()?;
    File::open(config.parent().unwrap())?.sync_all()?;
    Ok(())
}
fn programs(cfg: &AgentConfig) -> [(&str, &Path); 2] {
    [
        ("sing-box", Path::new(&cfg.core_path)),
        ("xray", Path::new(&cfg.xray_path)),
    ]
}
fn uninstall_node(confirm: bool) -> Result<()> {
    ensure!(
        confirm,
        "将断开本机所有代理连接，删除被控、更新服务、所有内核、本机凭据和未上报流量。确认请执行 astriva uninstall --confirm"
    );
    // Use the same cleanup implementation as panel-initiated retirement. Embedding
    // it keeps this command usable if an interrupted removal already deleted the helper.
    const CLEANUP: &str = include_str!("../../deploy/uninstall-agent.py");
    const PATH: &str = "/usr/bin:/bin:/usr/local/bin:/usr/sbin:/sbin:/usr/local/sbin";
    for python in ["python3", "python3.12", "python3.11", "python3.10", "python3.9"] {
        let mut interpreter = Command::new(python);
        interpreter.env("PATH", PATH);
        if interpreter
            .args(["-I", "-c", "import sys; sys.exit(sys.version_info < (3, 9))"])
            .status()
            .is_ok_and(|status| status.success())
        {
            return Err(Command::new(python)
                .env("PATH", PATH)
                .args(["-I", "-c", CLEANUP, "--local", "--confirm"])
                .exec())
                .context("无法启动本机卸载程序");
        }
    }
    anyhow::bail!("完整卸载需要安装节点时使用的 Python 3.9 或更高版本")
}

pub fn execute(op: Operation, config: &Path) -> Result<()> {
    ensure!(
        config == Path::new(CONFIG),
        "服务管理命令仅用于 Astriva 标准 systemd 安装"
    );
    if let Operation::Uninstall { confirm } = op {
        return uninstall_node(confirm);
    }
    if let Operation::Logs { lines, follow } = op {
        let mut cmd = Command::new("journalctl");
        cmd.args(["--no-pager", "-u", UNIT, "-n", &lines.to_string()]);
        if follow {
            cmd.arg("-f");
        }
        ensure!(cmd.status()?.success(), "无法读取服务日志");
        return Ok(());
    }
    if let Operation::Status = op {
        println!(
            "代理内核策略：{}",
            if paused(config)? {
                "已停用"
            } else {
                "按主控配置运行"
            }
        );
        ensure!(
            Command::new("systemctl")
                .args(["--no-pager", "--full", "status", UNIT])
                .status()?
                .success(),
            "被控服务未处于运行状态"
        );
        return Ok(());
    }
    let Operation::Core { action } = op else {
        unreachable!()
    };
    ensure!(
        Command::new("id").arg("-u").output()?.stdout == b"0\n",
        "请用 root 或 sudo 执行"
    );
    ensure!(
        config.with_file_name("managed-by-astriva").is_file(),
        "未找到 Astriva 安装标记"
    );
    let lock = File::open(config.parent().unwrap())?;
    lock.lock()?;
    let cfg: AgentConfig = serde_json::from_slice(&fs::read(config)?)?;
    match action {
        CoreAction::Start => {
            for (_, p) in programs(&cfg) {
                ensure!(p.is_file(), "缺少 {}，请先重新安装节点内核", p.display());
            }
            let was_paused = paused(config)?;
            if was_paused {
                fs::remove_file(flag(config))?;
                File::open(config.parent().unwrap())?.sync_all()?;
            }
            if let Err(e) = ctl(if was_paused { "restart" } else { "start" }) {
                if was_paused {
                    set_pause(config)?;
                    ctl("try-restart")?;
                }
                return Err(e);
            }
        }
        CoreAction::Stop => {
            set_pause(config)?;
            ctl("try-restart")?;
        }
        CoreAction::Uninstall { confirm } => {
            ensure!(
                confirm,
                "会断开该节点上全部代理连接；确认卸载请追加 --confirm"
            );
            let dir = Path::new(PROGRAMS);
            ensure!(dir.canonicalize()? == dir, "内核目录包含软链接");
            for (name, p) in programs(&cfg) {
                ensure!(p == dir.join(name), "检测到自定义内核路径，取消卸载");
                match fs::symlink_metadata(p) {
                    Ok(m) => ensure!(m.file_type().is_file(), "内核不是普通文件：{}", p.display()),
                    Err(e) if e.kind() == ErrorKind::NotFound => (),
                    Err(e) => return Err(e.into()),
                }
            }
            set_pause(config)?;
            // try-restart waits for systemd to retire the entire old control group.
            ctl("try-restart")?;
            for (_, p) in programs(&cfg) {
                match fs::remove_file(p) {
                    Ok(()) => (),
                    Err(e) if e.kind() == ErrorKind::NotFound => (),
                    Err(e) => return Err(e).with_context(|| format!("无法删除 {}", p.display())),
                }
            }
            File::open(dir)?.sync_all()?;
            ctl("try-restart")?;
        }
    }
    Ok(())
}
