import { Activity, RefreshCw } from "lucide-react";
import { useContext, useEffect, useState } from "react";
import { Context, Message } from "../network";
type Counts = {
  completed: number;
  success: number;
  failed: number;
  rejected: number;
  transport_errors: number;
  duration_us: number;
  max_duration_us: number;
};
type Minute = Counts & { minute: number };
type Queue = {
  pending_entries: number;
  durable_entries: number;
  sending_entries: number;
  oldest_unacked_seconds: number;
  persistence_healthy: boolean;
  write_in_progress: boolean;
  confirmed_batches: number;
  failed_batches: number;
  uptime_seconds: number;
};
type Data = {
  controller: {
    since: number;
    uptime_seconds: number;
    lanes: { name: string; active: number; totals: Counts; peak?: { at: number; server_id: number | null; status: number } | null }[];
    minutes: Minute[];
    errors: {
      at: number;
      lane: string;
      server_id: number | null;
      transport: string;
      status: number | null;
      kind: string;
    }[];
  };
  connections: number[];
  agents: {
    servers: number;
    stale: number;
    unsupported: number;
    pending: number;
    durable: number;
    sending: number;
    oldest_seconds: number;
    unhealthy: number;
  };
  servers: {
    id: number;
    name: string;
    last_seen: string | null;
    fresh: boolean;
    queue: Queue | null;
    error: string;
  }[];
};
const names: Record<string, string> = {
  telemetry: "流量与设备上报",
  admission: "设备准入",
  control: "配置同步",
};
const time = (t: number) =>
  new Intl.DateTimeFormat("zh-CN", {
    timeZone: "Asia/Hong_Kong",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  }).format(new Date(t * 1000));
const errors = (c: Counts) => c.failed + c.rejected + c.transport_errors;
function Metric({
  title,
  value,
  caption,
}: {
  title: string;
  value: number;
  caption: string;
}) {
  return (
    <div className="metric">
      <div className="metric-top">
        <span>{title}</span>
        <Activity size={18} />
      </div>
      <strong>{value.toLocaleString()}</strong>
      <p>{caption}</p>
    </div>
  );
}
export function Communications() {
  const request = useContext(Context),
    [data, setData] = useState<Data | null>(null),
    [error, setError] = useState(""),
    [tick, refresh] = useState(0);
  useEffect(() => {
    let alive = true,
      timer: ReturnType<typeof setTimeout>;
    const load = async () => {
      try {
        if (!document.hidden) {
          const d = await request<Data>("/admin/communications");
          if (alive) {
            setData(d);
            setError("");
          }
        }
      } catch (e) {
        if (alive) setError((e as Error).message);
      } finally {
        if (alive) timer = setTimeout(load, 10000);
      }
    };
    load();
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [request, tick]);
  const d = data,
    max = d
      ? Math.max(1, ...d.controller.minutes.map((m) => m.success + errors(m)))
      : 1;
  return (
    <section className="card" aria-label="主控与被控通讯监测">
      <div className="card-heading">
        <div>
          <h2>主控与被控通讯</h2>
          <p>每 10 秒刷新 · 每分钟处理情况 · HKT</p>
        </div>
        <button
          type="button"
          className="icon-btn bordered"
          aria-label="刷新通讯监测"
          onClick={() => refresh((v) => v + 1)}
        >
          <RefreshCw size={17} />
        </button>
      </div>
      <Message text={error} />
      {!d ? (
        <p className="muted">正在读取通讯状态…</p>
      ) : (
        <>
          <div className="metrics">
            <Metric
              title="主控处理中"
              value={d.controller.lanes.reduce((n, l) => n + l.active, 0)}
              caption="含等待数据库或配置锁的请求"
            />
            <Metric
              title="被控待确认记录"
              value={d.agents.pending}
              caption={`已落盘 ${d.agents.durable} · 本次发送 ${d.agents.sending}`}
            />
            <Metric
              title="每分钟处理成功"
              value={
                d.controller.minutes[d.controller.minutes.length - 2]
                  ?.success || 0
              }
              caption="最近完整一分钟 · 同步、上报与验证"
            />
            <Metric
              title="累计通讯报错"
              value={d.controller.lanes.reduce(
                (n, l) => n + errors(l.totals),
                0,
              )}
              caption={`本次主控运行以来 · ${Math.floor(d.controller.uptime_seconds / 60)} 分钟`}
            />
          </div>
          <p className="muted">
            已启用服务器 {d.agents.servers} · 离线或数据过期 {d.agents.stale} ·
            尚未提供队列信息 {d.agents.unsupported} · 当前异常{" "}
            {d.agents.unhealthy} · 最久未确认 {d.agents.oldest_seconds} 秒
          </p>
          <div className="table-scroll">
            <table>
              <thead>
                <tr>
                  <th>通道</th>
                  <th>WSS 连接</th>
                  <th>处理中</th>
                  <th>成功</th>
                  <th>处理失败</th>
                  <th>请求拒绝</th>
                  <th>连接异常</th>
                  <th>平均 / 最长耗时</th>
                </tr>
              </thead>
              <tbody>
                {d.controller.lanes.map((l, i) => (
                  <tr key={l.name}>
                    <td>{names[l.name]}</td>
                    <td>{d.connections[i]}</td>
                    <td>{l.active}</td>
                    <td>{l.totals.success}</td>
                    <td>{l.totals.failed}</td>
                    <td>{l.totals.rejected}</td>
                    <td>{l.totals.transport_errors}</td>
                    <td title={l.peak ? `历史峰值：${new Date(l.peak.at * 1000).toLocaleString("zh-CN", { timeZone: "Asia/Hong_Kong" })} HKT · 服务器 ${l.peak.server_id ?? "未记录"} · 状态 ${l.peak.status}` : undefined}>
                      {(
                        l.totals.duration_us /
                        Math.max(1, l.totals.completed) /
                        1000
                      ).toFixed(1)}{" "}
                      / {(l.totals.max_duration_us / 1000).toFixed(1)} ms
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <div style={{ marginTop: 20 }}>
            <h3>最近 60 分钟</h3>
            <p className="muted">
              蓝色：成功 · 红色：失败、拒绝与连接异常；当前分钟持续累计。
            </p>
            <svg
              viewBox="0 0 720 160"
              style={{ width: "100%", height: 160, display: "block" }}
              role="img"
              aria-label="最近60分钟通讯处理量"
            >
              {d.controller.minutes.map((m, i) => {
                const good = (m.success / max) * 125,
                  bad = (errors(m) / max) * 125;
                return (
                  <g key={m.minute}>
                    <title>
                      {time(m.minute)}：成功 {m.success}，失败 {m.failed}，拒绝{" "}
                      {m.rejected}，连接异常 {m.transport_errors}
                    </title>
                    <rect
                      x={i * 12 + 1}
                      y={135 - good}
                      width={9}
                      height={Math.max(good, 0.5)}
                      fill="#537bb5"
                    />
                    <rect
                      x={i * 12 + 1}
                      y={135 - good - bad}
                      width={9}
                      height={bad}
                      fill="#bd5555"
                    />
                    {i % 15 === 0 && (
                      <text
                        x={i * 12}
                        y={155}
                        fontSize={11}
                        fill="currentColor"
                      >
                        {time(m.minute).slice(0, 5)}
                      </text>
                    )}
                  </g>
                );
              })}
            </svg>
          </div>
          <p className="muted" style={{ marginTop: 16 }}>
            主控统计自{" "}
            {new Intl.DateTimeFormat("zh-CN", {
              timeZone: "Asia/Hong_Kong",
              dateStyle: "short",
              timeStyle: "medium",
            }).format(new Date(d.controller.since * 1000))}{" "}
            起，重启后归零。请求拒绝含限流和格式校验；正常的设备额度拒绝不计为通讯错误。
          </p>
        </>
      )}
    </section>
  );
}
