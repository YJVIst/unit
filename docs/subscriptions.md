# 客户端订阅

从 v0.8.0 起支持六类专用配置及通用 Base64。生成发生在主控本机，仅包含用户有效套餐授权的节点；无需把订阅令牌交给第三方转换服务。旧 `format=clash` 和默认 sing-box 链接继续有效。

| 模板参数 | 对应客户端 | 当前节点支持 |
| --- | --- | --- |
| `sing-box` | sing-box 1.12+，建议使用当前版本 | AnyTLS、SS2022 三种算法、HTTP obfs |
| `clash` | 使用 Meta 内核的 Clash 客户端 | 同下；不代表停止维护的普通 Clash 内核支持 AnyTLS |
| `clashmeta` / `mihomo` | Mihomo、Clash Verge Rev、Clash Meta for Android | AnyTLS、SS2022 三种算法、HTTP obfs |
| `stash` | Stash；AnyTLS 需 iOS/tvOS 3.3+ 或 macOS 4.1+ | AnyTLS、SS2022 AES128/AES256、HTTP obfs |
| `surge` | Surge；AnyTLS 需 iOS 5.17+ 或 Mac 6.4.3+ | AnyTLS、SS2022 AES128/AES256、HTTP obfs |
| `surfboard` | Surfboard 2.27+ | AnyTLS、SS2022 AES128/AES256、HTTP obfs |
| `base64` / `general` | 支持对应 URI 的客户端 | 节点 URI 列表；不包含客户端分流策略 |

协议支持以客户端实际版本为准。官方参考：[Stash](https://stash.wiki/en/proxy-protocols/proxy-types)、[Surge AnyTLS](https://manual.nssurge.com/policies/anytls.html)、[Surge SS](https://manual.nssurge.com/policies/shadowsocks.html)、[Surfboard](https://getsurfboard.com/docs/changelog/)、[Mihomo](https://wiki.metacubex.one/config/proxies/ss/)。

专用模板包含节点选择、自动测速及基础分流；Clash 系、Stash、Surge、Surfboard 另有故障切换组。局域网地址、`.local`、`.lan`、`.cn` 直连，其他流量走所选代理；不依赖远程规则集下载。这是基础策略，不是完整中国 IP/域名库。默认不开放局域网代理或远程控制器。sing-box 使用现代 DNS 类型与路由 action，不包含废弃的 dns-out/block 出站。

Stash、Surge、Surfboard 不下发 SS2022 ChaCha 节点，响应头 `X-Astriva-Excluded-Nodes` 记录过滤数量；没有兼容节点时返回 HTTP 422 及原因，不生成空配置。SS2022 AES 多用户密码保留 `server-key:user-key`。自签证书按客户端字段嵌入证书或 SHA256 指纹，只有管理员明确允许不安全连接才跳过校验。通用 AnyTLS URI 无跨客户端统一的证书固定字段，自签节点应使用专用模板。

Clash/Meta/Stash 返回 JSON（YAML 1.2 的子集），客户端可直接作为配置解析；Surge/Surfboard 返回 INI，并附带原订阅自动更新地址。所有格式保留流量/到期响应头和六小时更新建议，禁止缓存。用户面板继续只显示节点名称、状态、协议与倍率，连接凭据仅在经过令牌验证的订阅中提供。

## v2rayN 与 v2rayNG

使用用户中心对应的订阅地址，面板将按客户端支持范围返回 Xray 配置。
