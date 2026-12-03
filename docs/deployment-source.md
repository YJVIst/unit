# 手动从源码编译并部署

本教程默认编译 Rust 主控与 React 前端，生成仅含主控的安装包，再执行二进制手动教程中的数据库、管理员、systemd、Nginx 与证书步骤。文末另列 Rust agent、sing-box 和 Xray 的可选节点包构建步骤。

适用 Debian 12/13 或 Ubuntu 22.04/24.04、amd64/arm64。编译建议 4 GB 内存、10 GB 可用磁盘；安装后的运行环境不需要这些编译工具。以下命令在 root 终端按顺序执行，使用 `/opt/astriva-build` 作为编译目录。

如果希望上传压缩包后直接在选定目录安装，请使用[目录部署](https://github.com/YJVIst/Astriva/blob/main/docs/deployment-directory.md)；下面是逐步手动配置方式。

## 1. 准备工具链

```bash
apt-get update
apt-get install -y build-essential pkg-config openssl \
  git curl ca-certificates python3 tar xz-utils
install -d -m 755 /opt/astriva-build
cd /opt/astriva-build
```

使用 Rust 1.99.1。先下载 rustup 安装脚本，再执行：

```bash
curl --proto '=https' --tlsv1.2 -fsS https://sh.rustup.rs -o rustup-init.sh
sh rustup-init.sh -y --profile minimal --default-toolchain 1.99.1
. "$HOME/.cargo/env"
rustc --version
```

前端要求 Node.js 20.19+ 或 22.12+；以下固定 Node.js 22.21.1，通过官方校验表验证下载内容。sing-box 使用 Go 1.26.10；Xray 构建步骤通过 GOTOOLCHAIN 使用 Go 1.27.3。

```bash
case "$(uname -m)" in x86_64) NODE_ARCH=x64; GO_ARCH=amd64;; aarch64|arm64) NODE_ARCH=arm64; GO_ARCH=arm64;; *) exit 1;; esac
NODE_VERSION=v22.21.1
curl -fLO "https://nodejs.org/dist/${NODE_VERSION}/node-${NODE_VERSION}-linux-${NODE_ARCH}.tar.xz"
curl -fL "https://nodejs.org/dist/${NODE_VERSION}/SHASUMS256.txt" -o node-SHASUMS256.txt
awk -v f="node-${NODE_VERSION}-linux-${NODE_ARCH}.tar.xz" '$2 == f {print; found=1} END {if (!found) exit 1}' node-SHASUMS256.txt > node-selected.sha256
sha256sum -c node-selected.sha256
tar -xf "node-${NODE_VERSION}-linux-${NODE_ARCH}.tar.xz"
export PATH="/opt/astriva-build/node-${NODE_VERSION}-linux-${NODE_ARCH}/bin:$PATH"
node --version
```

```bash
python3 - <<'PY'
import hashlib,json,pathlib,tarfile,urllib.request
versions=json.load(urllib.request.urlopen('https://go.dev/dl/?mode=json&include=all',timeout=60))
import platform
arch={'x86_64':'amd64','aarch64':'arm64'}[platform.machine()]
version=next(v for v in versions if v['version']=='go1.26.10')
asset=next(f for f in version['files'] if f['os']=='linux' and f['arch']==arch and f['kind']=='archive')
p=pathlib.Path(asset['filename'])
p.write_bytes(urllib.request.urlopen('https://go.dev/dl/'+asset['filename'],timeout=120).read())
assert hashlib.sha256(p.read_bytes()).hexdigest()==asset['sha256'],'Go archive checksum mismatch'
# Official Go tarballs contain regular files/directories, no links or devices.
import os,shutil
root=pathlib.Path.cwd().resolve()
with tarfile.open(p) as t:
    for m in t:
        n=pathlib.PurePosixPath(m.name)
        if n.is_absolute() or '..' in n.parts or not (m.isfile() or m.isdir()): raise SystemExit('Unsafe archive')
        dest=root.joinpath(*n.parts)
        if not dest.resolve().is_relative_to(root): raise SystemExit('Unsafe archive path')
        if m.isdir(): dest.mkdir(parents=True,exist_ok=True)
        else:
            dest.parent.mkdir(parents=True,exist_ok=True)
            with os.fdopen(os.open(dest,os.O_WRONLY|os.O_CREAT|os.O_TRUNC|os.O_NOFOLLOW,0o600),'wb') as out:
                with t.extractfile(m) as src: shutil.copyfileobj(src,out)
            dest.chmod(0o755 if m.mode & 0o111 else 0o644)
PY
export PATH="/opt/astriva-build/go/bin:$PATH"
go version
```

## 2. 获取源码并构建

下方的 `unit` 是应用源码，`Astriva` 提供同版本二进制部署文档与运行时脚本。

```bash
cd /opt/astriva-build
git clone --depth 1 --branch v0.24.10 https://github.com/YJVIst/unit.git
git clone --depth 1 --branch v0.24.10 https://github.com/YJVIst/Astriva.git
cd unit
npm --prefix web ci
npm --prefix web run build
cargo build --release --locked -p astriva
case "$(uname -m)" in x86_64) ARCH=amd64;; aarch64|arm64) ARCH=arm64;; *) exit 1;; esac
```

前端必须先构建，Rust 主控会嵌入 `web/dist/`。此处使用本机默认 target，生成的主控依赖本机 glibc；在同系统部署，或为目标系统重新编译。官方发布的主控采用 musl 静态编译，避免跨发行版 glibc 问题。

`build-core.py` 校验 sing-box 1.14.4 固定上游压缩包哈希，应用设备准入、用户连接元数据与内容审计补丁，采用仓库锁定的安全修复依赖（`core-go.mod` / `core-go.sum`），启用统计 API，再生成 core 二进制、**对应的已打补丁源码包**、许可证和构建清单。不要直接拿普通官方内核替换：普通构建缺少本项目需要的用户设备准入和计量集成。

主控包不再携带被控和代理内核。接入命令会根据节点架构从 `YJVIst/Astriva-node` 下载；安装主控不需要本地构建这些程序。

## 3. 生成安装包与部署

```bash
python3 deploy/package-release.py --controller target/release/astriva \
  --arch "$ARCH" --distribution ../Astriva --output release
mkdir -p release/extracted
ASTRIVA_BUILD_VERSION=$(python3 -c 'import json; print(json.load(open("components.json"))["version"])')
tar -xzf "release/astriva-community-${ASTRIVA_BUILD_VERSION}-linux-${ARCH}.tar.gz" -C release/extracted
cd release/extracted/Astriva
./bin/astriva --version
```

从这里开始，目录结构与官方二进制包一致：

- 交互自动安装：`python3 deploy/install.py`，选择仅面板或完整 HTTPS。
- 完全手动部署：先运行下面的命令安装运行依赖，然后保持在当前解压目录，执行 [二进制手动部署](https://github.com/YJVIst/Astriva/blob/main/docs/deployment-binary.md) 的**第 2 节及之后全部步骤**，无需再次下载二进制。

```bash
apt-get update
apt-get install -y curl ca-certificates python3 openssl postgresql postgresql-client
```

编译目录只用于生成安装包；按部署步骤安装后，程序位于 `/usr/local/lib/astriva`，配置位于 `/etc/astriva/astriva.env`。数据库、管理员、systemd、HTTPS 与证书续签均按所选部署教程配置。

## 4. 编译检查

```bash
cd /opt/astriva-build/unit
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
npm --prefix web run build
```

HTTP/浏览器/压力测试需要**单独的、数据库名以 `_test` 结尾的 PostgreSQL 数据库**。它们会清空该测试库；不要用生产连接串。参见 [测试范围与安全说明](testing.md)。并行运行不同集成套件会相互删除数据，必须依次执行。

## 可选：构建可移植主控

在 amd64 Debian/Ubuntu 上可用 musl 构建静态主控：

```bash
cd /opt/astriva-build/unit
apt-get install -y musl-tools
rustup target add x86_64-unknown-linux-musl
CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=musl-gcc \
  cargo build --release --locked --features portable --target x86_64-unknown-linux-musl
```

然后把 `target/x86_64-unknown-linux-musl/release/astriva` 传给 `package-release.py --controller`。`portable` 保留为兼容构建选项；当前主控使用 Rustls，不需要编译 OpenSSL。跨架构 musl 构建还需要目标平台的链接器和完整交叉工具链。


## 可选：独立构建节点包

在同一源码目录执行。以下步骤在本机架构构建，不会把本机二进制混入另一架构包：

```bash
cargo build --release --locked -p astriva-agent
case "$(uname -m)" in x86_64) ARCH=amd64;; aarch64|arm64) ARCH=arm64;; *) exit 1;; esac
mkdir -p release-node
install -m 755 target/release/astriva-agent "release-node/astriva-agent-linux-${ARCH}"
python3 deploy/build-core.py --arch "$ARCH" --output-dir release-node
GOTOOLCHAIN=go1.27.3 python3 deploy/build-xray.py --arch "$ARCH" --output-dir release-node
python3 deploy/package-node-release.py --node-dir release-node --arch "$ARCH" --output release
```

节点包、两种内核对应的源码、许可和构建清单存入 `release`。
