# Xray 扩展节点

现有 AnyTLS、Shadowsocks 和其他标准协议继续使用 sing-box。VMess、VLESS、Trojan 选择 XHTTP 或 mKCP，或 VLESS 开启 VLESS Encryption 时，由 agent 自动启用配套 Xray。无需手动选择内核。没有这类节点时不启动 Xray。

本轮支持 XHTTP、mKCP 与 VLESS Encryption，不包括 MASQUE、TUN、透明代理、Cloudflare Tunnel、XDRIVE 云存储传输或反向代理入口。Xray 与 sing-box 使用独立进程和配置文件，共享套餐授权、设备限制与流量账本。

## 添加节点

1. 先更新服务器上的 agent 和配套内核，确认服务器详情显示 Xray 版本。
2. 节点管理选择 VMess、VLESS 或 Trojan，填写地址、端口、套餐。
3. 在传输中选择 `xhttp` 或 `mkcp`。VLESS 也可在 TCP 等兼容传输中启用 VLESS Encryption。
4. 选择证书方式并保存。证书支持自签、上传和 ACME；REALITY 支持 VLESS/Trojan TCP、XHTTP。Vision 仅用于兼容的 TCP + TLS/REALITY 组合。

端口 19091–19093 留给本机统计接口，不可用于节点。Xray 统计接口只监听回环地址，连接管理和设备准入使用权限受限的 Unix 套接字，不需要开放管理端口。

## 可选配置

- **XHTTP**：Host、路径、模式（auto / packet-up / stream-up / stream-one）、请求头、填充区间与位置、上传方法、会话和序列参数、上传位置与分块、请求大小、缓冲请求数、服务端流时长及 Xmux。请求头或 Cookie 上传只支持 packet-up；GET 也需要 packet-up。单次上传大小为 0 时，按上传位置自动选择分包大小。最大并发与最大连接数不可同时设置为正数。
- **mKCP**：MTU、TTI、上下行容量、拥塞窗口倍率、发送窗口；支持无混淆、mkcp-legacy 包头与 Salamander 密钥。此处容量为内核传输参数，不等同套餐限速。
- **VLESS Encryption**：X25519 或 ML-KEM-768 密钥、外观模式、0-RTT / 1-RTT、票据时长以及双向填充。私钥留空自动生成；编辑留空保留已有私钥，更换密钥类型会生成新密钥。私钥加密保存，不进入客户端订阅。

字段只接受已支持的结构化配置，不提供任意内核 JSON、文件路径或脚本执行入口。高级参数填写不兼容时会拒绝保存或部署，不能通过忽略配置来绕过校验。

## 订阅

账户中的 Xray JSON 链接完整保留扩展参数，可作为原生 Xray 配置使用。配置包含所有兼容出站；直接运行时默认使用第一个出站，使用其他节点可在客户端的自定义配置中选择或配置路由。

通用 Base64 格式支持 VLESS/Trojan 的 XHTTP，以及可表示的 VLESS Encryption 组合。客户端必须支持相应版本的 Xray、`extra` 与 `encryption` 参数。VMess 扩展和 mKCP 的完整高级参数请使用原生 JSON。

sing-box、Mihomo 等不支持这些扩展的订阅格式会过滤相应节点，响应头保留排除数量。自签证书且不允许不安全连接时，使用包含证书信任配置的原生 JSON，通用 URI 不会省略校验信息来强行导出。

## 证书与审计

ACME 仍由现有 sing-box 证书提供器统一申请和续签，Xray 自动读取证书文件。需要域名指向该服务器，且公网 TCP 80 可用于 HTTP 验证。首次申请未完成时显示等待证书，不会用自签证书替代。即使仅有 Xray 节点，ACME 场景仍保留 sing-box 证书服务进程。

审计中的域名、域名后缀、域名正则和目标端口会转换为 Xray 路由阻断规则；内容正则检查每条连接前 16 KiB 的可见明文，UDP 不跨数据包拼接。它不会解密用户访问的 HTTPS 内容。私有地址默认阻断。

累计流量使用独立内核运行编号，同一账本去重后按节点倍率入账。主控失联、租约过期、计量持久化失败或上报长期失败时，保护逻辑覆盖两个内核。

## 源码构建

保留现有 sing-box 构建流程，另构建 Xray：

```bash
# 需要 Python 3.10+、Go 1.27.4，以及 Rust 项目所需工具链
GOTOOLCHAIN=go1.27.4 python3 deploy/build-xray.py --output-dir releases --arch all
cargo build --release --workspace
```

脚本校验固定上游源码 SHA-256，再应用本项目的授权、连接控制和审计补丁。发行包必须同时携带 `xray-source.tar.gz`、`xray-LICENSE`、`xray-build.json` 及对应架构二进制。不要使用未经 Astriva 适配的官方 Xray 二进制替换，否则无法保证设备准入和审计行为。

上游资料：[Xray 配置](https://xtls.github.io/en/config/)、[VLESS Encryption](https://xtls.github.io/en/config/inbounds/vless.html)、[分享链接格式](https://github.com/XTLS/Xray-core/discussions/716)。
