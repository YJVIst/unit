# 客户端订阅

面板可以生成下列客户端的完整配置，也可以生成通用 Base64 节点列表。生成发生在主控本机，仅包含用户有效套餐授权的节点；无需把订阅令牌交给第三方转换服务。用户中心提供一条通用订阅链接。主控按请求的 User-Agent 选择下列模板，未知或空标识返回 Base64。已有带 `format` 参数的链接继续使用指定模板。

| 模板参数 | 对应客户端 | 当前节点支持 |
| --- | --- | --- |
| `sing-box` | sing-box 1.12+，建议使用当前版本 | AnyTLS、SS2022 三种算法、HTTP obfs |
| `clash` | 使用 Meta 内核的 Clash 客户端 | 同下；不代表停止维护的普通 Clash 内核支持 AnyTLS |
| `clashmeta` / `mihomo` | Mihomo、Clash Verge Rev、Clash Meta for Android | AnyTLS、SS2022 三种算法、HTTP obfs |
| `stash` | Stash；AnyTLS 需 iOS/tvOS 3.3+ 或 macOS 4.1+ | AnyTLS、SS2022 AES128/AES256、HTTP obfs |
| `surge` | Surge；AnyTLS 需 iOS 5.17+ 或 Mac 6.4.3+ | AnyTLS、SS2022 AES128/AES256、HTTP obfs |
| `surfboard` | Surfboard 2.27+ | AnyTLS、SS2022 AES128/AES256、HTTP obfs |
| `egern` | Egern | AnyTLS、SS2022 |
| `xray` | Xray-core | VMess、VLESS、Trojan 的兼容配置 |
| `v2rayn` | v2rayN | 每个兼容的 Xray 节点生成一份可独立选择的配置 |
| `base64` / `general` / `v2rayng` | v2rayNG（Android）及支持对应 URI 的客户端 | 节点 URI 列表；不包含客户端分流策略 |

协议支持以客户端实际版本为准。官方参考：[Stash](https://stash.wiki/en/proxy-protocols/proxy-types)、[Surge AnyTLS](https://manual.nssurge.com/policies/anytls.html)、[Surge SS](https://manual.nssurge.com/policies/shadowsocks.html)、[Surfboard](https://getsurfboard.com/docs/changelog/)、[Mihomo](https://wiki.metacubex.one/config/proxies/ss/)。

### 分流规则

局域网地址和 `.local`、`.lan`、`.cn` 优先直连。完整配置还依据中国大陆域名库和 IPv4 / IPv6 网段分流，例如使用 `.com` 的国内服务也可命中直连规则。其余流量使用所选代理。私有 DoH 启用时沿用用户的节点解析配置。

| 客户端 | 规则来源与更新 |
| --- | --- |
| Clash Meta / Mihomo、Stash | 通过 HTTP rule-provider 读取 Loyalsoldier 的 Clash 域名和 CIDR 文件，每天检查更新。 |
| Surge、Surfboard | 分别用 DOMAIN-SET 和 RULE-SET 读取 Loyalsoldier 的 Surge 域名表和双栈 IP 表，每天检查更新。 |
| sing-box | 加载 SagerNet 的 geosite-cn 和 geoip-cn 二进制 SRS，每天检查更新，启用本地规则缓存。 |
| Egern | 加载 Repcz 的 Egern 原生 ChinaDomain 和 ChinaIP 规则，每天检查更新。 |
| Xray JSON、v2rayN | 使用客户端资源目录中的 `geosite.dat` 和 `geoip.dat`。独立运行 Xray 时需安装这两个文件，后续通过客户端资源更新功能或随内核更新。 |
| 通用 Base64 | 只包含节点 URI，使用导入客户端自己的分流设置。 |

远程列表通过公开 HTTPS 地址下载，首次导入需要能访问规则源。规则地址中不含订阅令牌或 DoH 密钥。

Stash、Surge、Surfboard 不下发 SS2022 ChaCha 节点，响应头 `X-Astriva-Excluded-Nodes` 记录过滤数量；没有兼容节点时返回 HTTP 422 及原因，不生成空配置。SS2022 AES 多用户密码保留 `server-key:user-key`。自签证书按客户端字段嵌入证书或 SHA256 指纹，只有管理员明确允许不安全连接才跳过校验。通用 AnyTLS URI 无跨客户端统一的证书固定字段，自签节点应使用专用模板。

Clash/Meta/Stash 返回 JSON（YAML 1.2 的子集），客户端可直接作为配置解析；Surge/Surfboard 返回 INI，并附带原订阅自动更新地址。所有格式保留流量/到期响应头和六小时更新建议，禁止缓存。用户面板继续只显示节点名称、状态、协议与倍率，连接凭据仅在经过令牌验证的订阅中提供。

## v2rayN 与 v2rayNG

Android 版 v2rayNG 刷新用户中心的通用订阅链接时会收到 Base64 节点列表，其中 Shadowsocks 2022 节点使用 `ss://` 链接。已有的 `?format=v2rayng` 地址也返回同一列表。桌面 v2rayN 继续接收逐节点的 Xray JSON 配置。
