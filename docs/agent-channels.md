# 被控通信与容量配置

从主控 0.10.6、agent 0.8.0、定制 sing-box 1.14.4-yjunit.4 起，每台服务器的 agent 建立三条经过证书验证和令牌认证的 WSS 连接。同一服务器上的多个代理节点共用连接，用户的代理流量不会经过主控或这些 WSS 通道。

| 通道 | 路径 | 用途 |
| --- | --- | --- |
| 身份验证 | `/api/agent/channel/admission` | 新连接的授权、套餐有效期、剩余流量及全局设备数量检查 |
| 流量与状态 | `/api/agent/channel/telemetry` | 累计流量入账、在线设备续租、运行状态 |
| 配置控制 | `/api/agent/channel/control` | 配置及授权变更推送、定期重新核验配置租约 |

WSS 使用现有 HTTPS 域名的 443 端口。令牌放在 Authorization 请求头中，不出现在 URL。每台服务器每种通道保留一个当前连接；重连会替换旧连接。连接失效后按带抖动的退避间隔重连。主控对帧大小、待处理请求、处理并发和响应等待设置上限；排队已满时返回暂时不可用，不在本地放行用户。

节点内核通过 agent 数据目录内权限为 `0600` 的 Unix socket 请求身份验证，由 agent 转发给主控。该 socket 不监听公网端口。旧内核仍可直接使用 HTTPS 验证接口；旧 agent 的 HTTPS 上报和配置接口继续保留。维护程序的更新检查接口保持兼容。

## 升级与反向代理

先更新主控，再通过服务器管理更新 agent 和定制内核。节点更新会短暂重启代理服务。**不要直接换成上游原版 sing-box**，它没有 Astriva 的设备准入及配套能力。

新安装脚本和宝塔伪静态模板已经包含 WebSocket 转发。已有站点需在原 HTTPS `server {}` 内加入以下路径；修改端口以匹配本机主控，然后检查配置并重载 Nginx：

```nginx
location ^~ /api/agent/channel/ {
    proxy_pass http://127.0.0.1:18220;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_read_timeout 75s;
    proxy_send_timeout 75s;
    proxy_buffering off;
}
```

```bash
nginx -t && systemctl reload nginx
```

宝塔用户可使用安装包 `deploy/baota-proxy.conf.example` 的对应配置段，保留自己的 SSL、证书验证及网站其他配置。主控更新不会擅自重写已有站点的 Nginx 配置。反向代理尚未允许 WebSocket 时，agent 自动使用 HTTPS 接口，授权和流量计费仍有效，但无法获得完整的长连接推送能力。

## 计费与失联保护

- agent 默认每三秒采样并批量发送累计计数。网络或数据库繁忙时实际确认会延迟，不能将其理解为零延迟逐字节计费。
- 累计计数按服务器、运行批次、授权、节点标识去重。主控只计入高于已确认值的增量；重复、乱序或丢失响应后的重试不会再次扣费。
- 倍率以万分之一为单位存储；每个方向按 `floor(累计字节 × 倍率 / 10000)` 的前后差额计费，避免每次小增量单独取整造成误差。原始上下行与套餐扣量分别记录。
- 同一运行批次不能变更倍率。节点倍率更新后，新配置启动新批次；旧批次延迟补报仍使用已经授权的旧倍率。
- 本地待确认计数先保存到私有文件，只有明确的入账成功确认才能清理。上报失败、断线或重启不主动清空这些记录；日志损坏时停止启动并保留原文件。
- 配置租约与计量确认分别检查，最长为 60 秒；普通 WSS Ping/Pong 和成功心跳不能续期配置授权。被拒绝的计量上报会立即阻止代理继续运行，长期无法确认则在计量租约过期后停止。
- 到期用户会从本地有效配置中排除。主控的新连接检查及在线设备续租也核验到期、禁用、流量耗尽、套餐和节点绑定；数据库提交撤销后发送配置变更通知。通知丢失时另有定期配置核验。
- 多节点并发使用和短周期上报存在统计延迟，因此不承诺在额度最后一个字节处零超量截断。确认耗尽后拒绝新连接并撤销既有授权，不会因 WSS 重连恢复过期权限。

## 主控资源隔离

四组 PostgreSQL 连接池分别处理面板交互、流量/设备上报、新连接验证、WSS 配置控制。默认按进程可用 CPU 数计算，目标分别为 `2 × CPU`、`4 × CPU`、`2 × CPU`、`CPU`，每组至少 2、最多 256 个连接。随后按 PostgreSQL 可用连接预算缩减，控制池包含一个通知监听连接。

例如 4 核且数据库预算充足时为 `8 / 16 / 8 / 4`；16 核且预算充足时为 `32 / 64 / 32 / 16`。连接池上限不是预先占满的连接数量。默认总预算为 PostgreSQL 非保留连接的 75%，且至少保留四个连接供其他客户端使用。数据库与主控不在同一台机器、数据库供多个应用使用或运行多个主控进程时，应主动分配各进程预算；系统无法推断其他应用将来需要的连接数。

可在环境文件中覆盖：

```ini
# 示例；不要不加判断地套用到所有服务器。
ASTRIVA_DB_CONNECTION_BUDGET=36
ASTRIVA_DB_CONNECTIONS=8
ASTRIVA_AGENT_DB_CONNECTIONS=16
ASTRIVA_ADMISSION_DB_CONNECTIONS=8
ASTRIVA_CONTROL_DB_CONNECTIONS=4
```

未填写的池按 CPU 和剩余预算自动配置。显式配置超出预算时拒绝启动并解释原因，不会静默抢占数据库全部连接。启动日志 `controller resource budget` 显示最终分配。WSS 全局处理并发和待处理报文内存预算随对应连接池增长，同时保留有界队列与单连接限额。仅增大连接池可能增加数据库竞争，应先看 CPU、锁等待和查询耗时。

Rust 异步运行时默认使用可用 CPU；部署在容器内时还受 CPU 配额和宿主机限制。新安装的 systemd 服务不再将主控限制为固定 512 MB、节点限制为固定 768 MB：主控软/硬内存阈值为物理内存的 40% / 50%，agent 连同代理内核为 65% / 75%，还受父级 cgroup 更严格的限制，参见 [systemd 资源控制说明](https://www.freedesktop.org/software/systemd/man/251/systemd.resource-control.html)。主控文件描述符上限为 131072，agent 为 262144，任务数上限为 4096。这些是资源保护上限，不代表预先占用这些资源，也不代表连接容量承诺。

已有服务升级不会覆盖管理员自定义的 systemd 策略。使用 `systemctl cat astriva`、`systemctl show astriva -p EffectiveMemoryMax -p LimitNOFILE -p TasksMax` 检查旧限制；节点将服务名换成 `astriva-agent`。如需调整，使用 `systemctl edit` 添加 `[Service]` 覆盖项，再执行 `systemctl daemon-reload` 并择时重启对应服务。共机部署、容器和其他业务较多的服务器，应按实际资源份额设置字节上限，避免多个服务同时消耗各自的最大份额。

当前无需安装 Redis 或额外消息队列。agent 只上传未确认或有变化的累计计数，确认清理与采样合并使用索引查找，避免在线人数增长时反复扫描整个待发列表。闲置用户不重复产生流量写入，但在线设备仍按周期续租，配置和计量失联保护保持有效。PostgreSQL 提交成功才发送计量确认；配置通知丢失由持久版本号与周期核验补偿。未来拆分多主控时需另外处理跨进程连接替换和任务协调，不能仅启动多个副本就视为完成集群支持。

当前选择依据是减少每次请求的工作量，再扩大有效并发。Redis 可用于未来的共享临时状态，但普通 [Pub/Sub](https://redis.io/docs/latest/develop/pubsub/) 不保证离线消息补发，[复制与 WAIT](https://redis.io/docs/latest/operate/oss_and_stack/management/replication/) 也不等于强一致账本；不能据此提前确认流量入账。PgBouncer 适合管理大量数据库客户端连接，不能消除实际 SQL 更新成本，而且其 [事务池模式](https://www.pgbouncer.org/features.html) 不支持本项目当前使用的 LISTEN 和会话 SET，不能直接套在所有连接前面。需要外部组件时应先完成相同负载下的对比和故障恢复验证，不将其作为千节点安装的强制依赖。


1000 台服务器通常对应 3000 条 WSS。反向代理的连接额度还需计入代理到主控的连接：Nginx 每条代理连接通常占用客户端和上游两个连接。检查服务的文件描述符限制、Nginx `worker_connections`、数据库连接预算，以及系统服务的内存限制。README 中的低配最低建议适用于小规模运行，不能作为千服务器容量保证。

容量还取决于每台服务器活跃用户数、新建连接速率、授权分布和配置变更频率。压测应同时检查三秒上报是否跟得上、验证延迟、重连恢复、累计账目及数据库锁等待，不能仅以建立了多少条 WSS 判断可承载容量。

节点执行 `journalctl -u astriva-agent --since '10 minutes ago'`，可查看三个通道的连接及重连记录；出现 `WSS telemetry/admission/control 已连接` 表示对应通道握手成功。它只证明通信通道建立，不能代替检查用户授权、流量确认和配置应用结果。
