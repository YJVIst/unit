# 代理节点协议

本功能补全代理节点，不提供 TUN、透明代理或 Cloudflare Tunnel。现有 AnyTLS 与 Shadowsocks 节点继续使用原配置。

先更新服务器的 agent 与配套 Astriva 内核，再在「节点管理 → 添加节点」选择协议。所有节点都需要绑定套餐，账户使用同一份代理密码；协议使用 UUID 时使用该 UUID。SOCKS、HTTP、Mixed、Naive 的认证用户名由账户 ID 稳定生成，修改套餐、倍率或节点名称不改变客户端认证用户名。

## 配置

| 协议 | 可配置内容 |
| --- | --- |
| AnyTLS | 保留原有端口、地址、SNI、TLS 证书、Padding Scheme |
| Shadowsocks 2022 | 保留原有三种算法、TCP 与 none / HTTP 伪装 |
| VMess | TCP / WebSocket / HTTP / gRPC / HTTPUpgrade / QUIC、TLS、加密方式、alterId、填充、包编码、复用 |
| VLESS | 同上六种传输、TLS / REALITY、Vision、包编码、复用；Vision 需 TCP 与 TLS / REALITY，不能与复用同时启用 |
| Trojan | 六种传输、TLS / REALITY、复用；REALITY 仅支持 TCP |
| Hysteria | 上下行带宽、混淆、QUIC 参数、TLS |
| Hysteria2 | 带宽、BBR 参数、Salamander / Gecko 混淆、伪装响应、QUIC 参数、TLS |
| TUIC | 拥塞算法、0-RTT、心跳、认证超时、UDP 中继方式、QUIC 参数、TLS |
| Naive | HTTPS / HTTP3、QUIC 拥塞算法、UDP over TCP；必须校验证书 |
| SOCKS5 | 认证、TCP / UDP、UDP over TCP |
| HTTP / Mixed | 账户认证、可选 TLS；Mixed 允许 SOCKS 与 HTTP 共用入口 |
| Snell | 5 / 6 服务端、PSK、多用户密钥、模式、5 版 HTTP / TLS 混淆 |
| ShadowTLS 3 | 握手目标、严格模式，封装经过认证的 SS2022 AES 内层；不创建裸的无认证代理 |

新协议 TLS 支持自签、上传证书、ACME。Naive 自签证书有效期为 90 天以满足 Chromium 校验要求；长期使用推荐 ACME。REALITY 配置握手目标与 SNI，系统生成 X25519 密钥与 Short ID，也允许填写已有私钥。私钥、混淆密码、PSK 等加密保存，管理员读取节点列表不会返回明文；编辑时留空保留原值。更改 Short ID 或密钥后应重新拉取订阅。

请求头、路径、Host、gRPC 服务名、ALPN、超时、窗口大小等选项在相关协议的配置中展开。面板使用固定字段校验，不接收任意内核 JSON 或本机文件路径。TLS / 传输 / 复用存在冲突时，保存接口会拒绝配置。

## 客户端与订阅

Sing-box 模板覆盖上述协议；客户端还需要具备相应版本和编译功能。Naive 客户端需要支持 Cronet 的构建，REALITY 需要 uTLS。服务端的配套二进制包含所需入站协议功能。

Mihomo、Stash、Surge、Surfboard、通用 URI 的能力不同，不能将 sing-box 的全部选项直接复制过去。模板只下发可以表示的组合，响应头 `X-Astriva-Excluded-Nodes` 显示排除数量；全部节点不兼容时返回错误，避免产生不可用的空订阅。例如：

- Mihomo 不下发 Naive、此处的多用户 Snell、V2Ray QUIC 传输、VLESS / Trojan HTTP 传输和 Gecko 混淆。
- Surge / Surfboard 的新增节点仅包含兼容的 HTTP、SOCKS 与普通 TLS TCP Trojan。
- 通用 URI 不下发需要随订阅携带自签证书信任材料的新节点；优先使用专用配置订阅。
- UDP over TCP 配置使用 sing-box 专用模板。实测 Mihomo 的 VLESS HTTP/2 TCP 可用，但三种 UDP 包编码均超时，因此该组合仅下发到 sing-box 模板。

Snell 多用户功能与传统单 PSK Snell 配置不同，不能仅改协议名就导入所有客户端。ShadowTLS 配置包含外层握手与内层 SS 两个出站，用户只选择完整代理节点。

## 授权、流量与运维

所有新协议进入统一的设备准入、授权和流量计量流程。无授权用户时不开放无需认证的 SOCKS / HTTP 等监听。流量保留累计计数、运行 ID 去重与节点倍率，倍率调整不改变用户密码。失去主控授权租约、套餐过期、撤销授权、流量耗尽会拒绝继续使用。

协议支持以固定内核版本及实测组合为准；升级上游内核必须重新构建配套补丁并进行回归，不能直接替换官方原版二进制绕过计量和准入。

官方参考：[代理入站](https://sing-box.sagernet.org/configuration/inbound/)、[TLS](https://sing-box.sagernet.org/configuration/shared/tls/)、[传输](https://sing-box.sagernet.org/configuration/shared/v2ray-transport/)。
