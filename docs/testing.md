# 测试与安全边界

每次发布应运行 Rust 静态检查、单元测试、前端构建、真实 PostgreSQL 接口回归、浏览器流程、安装验证和依赖审计。测试通过不代表不存在未知漏洞，也不能保证所有供应商网络和系统配置都相同。

## 可复现的接口与浏览器测试

测试数据库连接放在仅自己可读的文件中：

```ini
DATABASE_URL=postgres://test_user:TEST_PASSWORD@127.0.0.1:5432/astriva_test
ASTRIVA_ORIGIN=http://127.0.0.1:18221
ASTRIVA_LISTEN=127.0.0.1:18221
ASTRIVA_DATA_KEY=使用openssl_rand_-hex_32生成的64位十六进制值
```

```bash
chmod 600 /path/to/test.env
export ASTRIVA_TEST_ENV=/path/to/test.env
export ASTRIVA_RELEASE_DIR=/path/to/release-node
export ASTRIVA_TEST_CORE="$ASTRIVA_RELEASE_DIR/sing-box-linux-amd64"
python3 tests/aff_users.py target/release/astriva
npx --prefix web playwright install --with-deps chromium webkit
node tests/browser.mjs target/release/astriva
python3 tests/scale.py target/release/astriva
```

`scale.py` 输出的私有目录包含 `scale-fixture.json`（含测试连接串和测试账户），继续使用该文件：

```bash
python3 tests/mixed_load.py target/release/astriva /path/to/scale-fixture.json
node tests/layout.mjs target/release/astriva /path/to/scale-fixture.json
```

文件名以实际输出为准。不要公开测试运行目录；它可能包含测试密码、代理凭据和数据库连接串。

手机验证单独测试需要已经运行的测试站点：

```bash
ASTRIVA_BROWSER_ORIGIN=http://127.0.0.1:18221 node tests/mobile-turnstile.mjs
ASTRIVA_BROWSER_ORIGIN=http://127.0.0.1:18221 ASTRIVA_REAL_TURNSTILE=1 node tests/mobile-turnstile.mjs
```

前者模拟过期、浏览器不支持、窗口变化；后者加载 Cloudflare 官方测试 Site Key。两者只在浏览器拦截公共设置响应，不关闭服务端验证，不修改生产验证码密钥。自动化测试不能替代所有真实手机上的人工挑战。

安装终端与归档回归：`python3 tests/installer-tty.py`、`python3 tests/archive.py`。

## 重点安全边界

- 管理接口验证角色、会话、CSRF 与 Origin；敏感响应不缓存。
- 密码使用 Argon2；代理凭据、SSH 凭据和供应商密钥按用途加密或短期使用。
- agent 验证主控 TLS 证书，拒绝 HTTP 和跨域重定向；每服务器独立令牌。
- SSH 主机指纹必须确认；重装后重新确认新指纹，旧令牌失效。
- 流量按节点/用户授权与运行 ID 累积去重；请求重试不重复记账。
- 节点服务失去主控授权租约后停止；本机统计端口不对公网监听。
- 支付核验签名、金额、订单和支付方式，重复回调不重复入账；人工处理需管理员记录凭据。
- 自签证书专用订阅保留证书或指纹；通用 URI 不自动放宽 TLS 验证。
- 安装文件使用标准系统目录；密码、配置和恢复状态仅 root 可读。

依赖审计：`cargo install cargo-audit --locked` 后执行 `python3 tests/security-audit.py`，以及 `npm --prefix web audit`。SQLx 锁文件中的可选 MySQL/RSA 驱动未编译进 PostgreSQL 程序；审计脚本先验证所有目标实际依赖图，再限定忽略该未使用依赖的 RUSTSEC-2023-0071。若启用该驱动，脚本会停止。

历史负载与安装结果见 [v0.6.1 及后续补充验证记录](release-validation.md)，覆盖范围以记录中的版本为准。


## 工单与邮件回归

`tests/tickets_mail.py` 包含既有账户、节点、套餐、订单及钱包接口回归，再验证工单权限、优先级、状态筛选、分页、长对话、邮件模板转义、事务回滚与提现回复通知。它会清空指定测试数据库，仅允许数据库名以 `_test` 结尾：

```bash
ASTRIVA_TEST_ENV=/path/to/test.env python3 tests/tickets_mail.py /path/to/astriva
```

可提供 `ASTRIVA_TEST_SMTP_NAME`、`ASTRIVA_TEST_SMTP_CERT`、`ASTRIVA_TEST_SMTP_KEY` 启用实际 TLS SMTP 捕获测试。名称必须只解析到回环地址，证书必须有效且由系统支持的公共 CA 签发。收件服务仅接受 `.test` / `.invalid` 地址，不会向外投递。未提供这三项时仍运行入队与事务检查，但明确跳过 TLS 投递检查。不要使用生产邮箱凭据或生产数据库。

`tests/browser.mjs` 验证用户优先级选择、管理员无新建入口、两端左右气泡、状态筛选、长对话加载、移动端邮件预览，并保留桌面与手机截图。

## 维护与时区回归

```bash
python3 tests/backup_crypto.py /path/to/astriva
python3 tests/maintenance_archive.py
node tests/time.mjs
```

备份加密不需要数据库。维护故障注入必须使用独立 systemd 测试机和可销毁数据库，不得在生产数据上演练恢复。完整测试范围和未覆盖平台见 [v0.8.0 验证记录](maintenance-validation.md)。

## 找回密码回归

开发验证使用独立 `_test` 数据库及本地 TLS SMTP 捕获服务，仅接受 `.test` / `.invalid` 收件人，不向真实用户发送验收邮件。参见 `tests/recovery.py`、`tests/recovery-browser.mjs` 与 `tests/mobile-turnstile.mjs`。

## Shadowsocks 2022 回归

`tests/shadowsocks.py` 先运行原有身份与 AnyTLS 回归，再检查六种算法/伪装组合、密钥保存、三种订阅格式及协议字段验证。指定以下变量可运行真实被控和流量测试：

- `ASTRIVA_TEST_ENV`：独立 `_test` PostgreSQL 环境文件。
- `ASTRIVA_TEST_CORE`：本项目定制内核。
- `ASTRIVA_TEST_AGENT`：Rust agent。
- `ASTRIVA_TEST_AGENT_ORIGIN`：可信 HTTPS 测试入口，反向代理到测试主控，不能指向生产主控。
- `ASTRIVA_TEST_ECHO_ADDRESS`：本测试机可达的公网 IPv4，测试临时监听 TCP 18994，只接受本机来源。
- `ASTRIVA_TEST_MIHOMO`：可选独立 Mihomo 客户端，验证全部六种配置。

```bash
python3 tests/shadowsocks.py target/release/astriva
```

此测试会清空指定的测试数据库。不得与其他数据库回归同时运行。完整执行期间还占用 18090、18091、19091、19092、24000–24005 等测试端口，使用隔离环境并确保无其他监听。

`tests/shadowsocks-browser.mjs` 接受主控路径和上述测试输出的私有 `shadowsocks-fixture.json`，验证协议选择、条件字段、编辑、桌面与手机布局。该 fixture 包含测试账户，不能发布。

## Telegram 与多域名

`tests/telegram_domains.py` 在完整账务/邮箱登录回归后，使用本机 Telegram Bot API 协议模拟器和可信 TLS SMTP 捕获器验证绑定、通知、邮件解绑、管理员回复、来源校验、分页和桌面/移动端界面；不向真实 Telegram 或外部邮箱发送测试消息。其浏览器测试使用 `tests/telegram-domains-browser.mjs`。多域名的正向 DNS/HTTPS 检查需要另在实际指向当前实例的域名验收。

`tests/telegram-domain-layout.mjs` 接受主控路径与前一套测试生成的私有 `telegram-browser.json`，验证长 Telegram 用户名、绑定/解绑展开、自然高度卡片和域名操作按钮。域名操作使用浏览器模拟响应，真实 DNS/HTTPS 访问需另行验证；不要发布包含测试账户的 fixture。

`tests/shadowsocks_rollback.py` 在独立测试数据库中验证 SS 配置及迁移 24，确认清除试用 TLS 字段后地址、密码、端口与套餐绑定保留，AnyTLS 配置保持原样。

## 计量故障与账务锁回归

`tests/agent_reporting.py` 启动真实 Agent、内核和本机 HTTPS 测试主控。提供一张受 Agent 系统信任的测试证书，并将对应测试域名临时解析到 `127.0.0.1`；不要传入生产主控地址或生产节点令牌。测试需要本机 19091、19092 端口空闲。

```bash
export ASTRIVA_TEST_SMTP_NAME=test-controller.example.com
export ASTRIVA_TEST_SMTP_CERT=/path/to/fullchain.pem
export ASTRIVA_TEST_SMTP_KEY=/path/to/privkey.pem
python3 tests/agent_reporting.py target/release/astriva-agent /path/to/sing-box-linux-amd64
```

覆盖损坏日志原件保留、拒绝计量、无效成功响应、停止与恢复、持续上报故障及配置授权租约。计时场景约需三分钟。

先完成 `tests/telegram_domains.py` 的隔离数据库回归，再使用它输出目录中的 `telegram-browser.json` 运行：

```bash
python3 tests/audit_regression.py target/release/astriva /path/to/telegram-browser.json
```

该脚本要求数据库名以 `_test` 结尾，检查时间偏差后的累计流量重试幂等、可信代理审计 IP，以及持有账务锁时缺签名/错误签名回调仍能快速拒绝且不阻塞健康接口。测试凭据文件应保持私有，不得提交到仓库。

## BBR/FQ 安装验证

`python3 tests/tune_network.py` 使用命令模拟验证资源分档、默认关闭、重复安装、失败回滚与外部配置保护，不修改执行机网络。

`python3 tests/network_upgrade.py NEW_BINARY OLD_SCHEMA_30_BINARY` 验证 BBR 字段默认值与数据保留，以及安装脚本的配置、校验和令牌失效。数据库测试必须使用名称以 `_test` 结尾的独立数据库，通过 `ASTRIVA_TEST_ENV` 指定私有配置。

## 公开接口与管理员资源边界

使用独立、名称以 `_test` 结尾的 PostgreSQL 数据库，通过 `ASTRIVA_TEST_ENV` 指定配置。以下数据库测试会清空该测试库，不得指向业务数据库；同一测试库上的脚本必须串行运行。

`python3 tests/endpoint_boundaries.py target/release/astriva` 验证公开字段白名单、公告权限、管理员 JS 的 GET/HEAD 鉴权和撤销、路径别名拒绝、错误响应头、SQL 参数与 HTML/邮件头处理，以及注册验证码加密队列、故障重试、真实进程重启和验证码单次消费。脚本还执行桌面及手机浏览器检查；需先构建 `web/dist` 并安装 Playwright Chromium。

邮件测试沿用前文的 `ASTRIVA_TEST_SMTP_NAME`、`ASTRIVA_TEST_SMTP_CERT` 和 `ASTRIVA_TEST_SMTP_KEY`，测试域名必须解析到回环地址，证书必须受本机信任。捕获器仅接受 `.test` 或 `.invalid` 收件人，未提供邮件测试证书时本套测试会失败，不会将未执行的投递检查报告为通过。

`python3 tests/endpoint_upgrade.py NEW_BINARY OLD_0_13_1_BINARY` 验证 schema 37 → 38、已有注册验证码和账户保留，以及升级后注册、登录和重启行为。

前端构建同时检查管理员模块只能进入 `admin-assets/`，不生成 sourcemap。资源服务和 API 的后端鉴权是独立的检查层。使用自定义 CDN 时，还需在实际域名验证管理员资源不被边缘缓存；本地测试不能替代这一检查。

## 多服务器 DoH

先运行 `cargo test --locked -p astriva-doh`，验证本地快照授权、租约、父子区域隔离、防火墙、可信来源头、冻结后恢复，以及日志拆包大小与计数。然后在独立 `_test` PostgreSQL 数据库中串行运行：

```bash
python3 tests/doh_remote.py target/release/astriva
python3 tests/doh_resolver.py target/release/astriva
python3 tests/doh_firewall.py target/release/astriva
python3 tests/doh_monitor.py target/release/astriva
python3 tests/doh_probe.py target/release/astriva
```

使用 `ASTRIVA_TEST_ENV` 指向测试配置，地区库测试还需设置 `ASTRIVA_TEST_MMDB`。这些脚本会清空测试数据库，不能指向开发站或生产站业务数据库。

`doh_remote.py` 使用模拟 Cloudflare 和隔离数据库，覆盖多选位置、权限边界、共同快照、所有节点的授权撤销、服务器保护、日志去重、非法字段、DNS 批量恢复及代理开关。隔离测试预置证书，不调用真实 ACME。它不替代真实服务器的 TLS、Cloudflare 回源和断联恢复验证。

上线前在专用测试域名及节点验证：选择多台服务器，等待自动证书及健康检查完成后核对入口集合；分别测试 GET/POST、私有区域 NXDOMAIN、套餐隔离、冻结/解冻和重置密钥。仅中断 DoH 同步及日志路径，确认 30 秒租约到期拒绝，恢复后队列回传且原代理内核不中断。最后切回本机，恢复测试前的规则、域名记录及账户状态。真实 DNS 变更应仅针对明确授权的测试域名。

在授权的真实测试域名验证证书签发、TXT 清理、续签和两台服务器的 TLS 更新；核对代理关闭、代理开启、本机与远端混合、仅远端、移除其中一台时的记录集合。模拟供应商测试不能代替这些验证。
