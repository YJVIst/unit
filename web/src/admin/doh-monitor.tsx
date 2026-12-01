import { useEffect, useState } from "react";
import { api, Field, Notice, PageHeading, useRemote } from "../app-shared";
import { Message, Modal, Toggle } from "../network";

import { DohEvidence, IpDetails, firewallReasons } from "./doh-evidence";

type Row = Record<string, any>;
const outcomes: Record<string, string> = {
  blocked: "防火墙拦截",
  success: "成功",
  nxdomain: "域名不存在 / 未授权",
  refused: "拒绝查询",
  servfail: "上游失败",
  denied: "授权失效",
  rate_limited: "请求过频",
  invalid: "无效请求",
  unavailable: "服务不可用",
  error: "其他错误",
};
const kinds: Record<string, string> = {
  distinct_ips: "不同 IP 数",
  distinct_networks: "不同网段数（IPv4 /24 · IPv6 /64）",
  distinct_agents: "不同 UA 数",
  queries: "查询次数",
  failures: "非成功次数",
  nxdomain: "域名不存在 / 未授权次数",
};
const actions: Record<string, string> = {
  alert: "仅告警",
  freeze: "冻结订阅与令牌",
  disable_user: "停用账户",
  ignore: "暂时忽略",
  resolve: "标记已解决",
};
const states: Record<string, string> = {
  open: "待处理",
  handled: "已处理",
  ignored: "已忽略",
  resolved: "已解决",
};
const time = (v: string | number) =>
  new Intl.DateTimeFormat("zh-CN", {
    timeZone: "Asia/Hong_Kong",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  }).format(new Date(typeof v === "number" ? v * 1000 : v));
function Pager({
  cursor,
  setCursor,
  rows,
  more,
  size,
  setSize,
  busy,
}: {
  cursor: (number | null)[];
  setCursor: (v: (number | null)[]) => void;
  rows: Row[];
  more: boolean;
  size: number;
  setSize: (v: number) => void;
  busy: boolean;
}) {
  return (
    <div className="doh-log-pager">
      <span>第 {cursor.length} 页</span>
      <div className="row-actions">
        <select
          aria-label="每页数量"
          value={size}
          disabled={busy}
          onChange={(e) => {
            setSize(Number(e.target.value));
            setCursor([null]);
          }}
        >
          {[20, 50, 100, 200, 500].map((n) => (
            <option key={n} value={n}>
              {n} 条 / 页
            </option>
          ))}
        </select>
        <button
          className="secondary"
          disabled={busy || cursor.length === 1}
          onClick={() => setCursor(cursor.slice(0, -1))}
        >
          上一页
        </button>
        <button
          className="secondary"
          disabled={busy || !more || !rows.length}
          onClick={() => setCursor([...cursor, rows.at(-1)!.id])}
        >
          下一页
        </button>
      </div>
    </div>
  );
}
export function DohLogsPage() {
  const empty = {
    user: "",
    ip: "",
    ua: "",
    name: "",
    qtype: "",
    outcome: "",
    from: "",
    to: "",
  };
  const [draft, D] = useState(empty),
    [filters, F] = useState(empty),
    [cursor, C] = useState<(number | null)[]>([null]),
    [size, S] = useState(50),
    [error, E] = useState("");
  const q = new URLSearchParams({ limit: String(size) });
  Object.entries(filters).forEach(([k, v]) => {
    if (v) q.set(k, v);
  });
  if (cursor.at(-1)) q.set("before", String(cursor.at(-1)));
  const data = useRemote<{
    items: Row[];
    has_more: boolean;
    queued: number;
    dropped: number;
    last_flush: number;
  }>("/admin/doh/logs?" + q);
  const rows = data.data?.items ?? [];
  return (
    <>
      <PageHeading title="DoH 访问日志">
        <button
          className="secondary"
          disabled={data.loading}
          onClick={() => {
            C([null]);
            data.refresh();
          }}
        >
          刷新
        </button>
      </PageHeading>
      <Notice text={error || data.error} />
      <section className="card settings-card">
        <form
          onSubmit={(e) => {
            e.preventDefault();
            try {
              const next = { ...draft };
              for (const k of ["from", "to"] as const)
                if (next[k])
                  next[k] = new Date(next[k] + "+08:00").toISOString();
              if (next.from && next.to && next.from > next.to)
                throw Error("开始时间不能晚于结束时间");
              F(next);
              C([null]);
              E("");
            } catch (e) {
              E((e as Error).message);
            }
          }}
        >
          <div className="doh-filter-grid">
            {[
              ["user", "用户名 / 邮箱"],
              ["ip", "来源 IP"],
              ["ua", "客户端 UA"],
              ["name", "查询域名"],
            ].map(([key, label]) => (
              <Field key={key} label={label}>
                <input
                  value={draft[key as keyof typeof draft]}
                  maxLength={key === "ip" ? 45 : 253}
                  onChange={(e) => D({ ...draft, [key]: e.target.value })}
                />
              </Field>
            ))}
            <Field label="记录类型">
              <select
                aria-label="记录类型"
                value={draft.qtype}
                onChange={(e) => D({ ...draft, qtype: e.target.value })}
              >
                <option value="">全部类型</option>
                {[
                  "A",
                  "AAAA",
                  "HTTPS",
                  "SVCB",
                  "TXT",
                  "MX",
                  "NS",
                  "SOA",
                  "PTR",
                  "SRV",
                  "ANY",
                ].map((t) => (
                  <option key={t}>{t}</option>
                ))}
              </select>
            </Field>
            <Field label="查询结果">
              <select
                aria-label="查询结果"
                value={draft.outcome}
                onChange={(e) => D({ ...draft, outcome: e.target.value })}
              >
                <option value="">全部结果</option>
                {Object.entries(outcomes).map(([k, v]) => (
                  <option key={k} value={k}>
                    {v}
                  </option>
                ))}
              </select>
            </Field>
            {[
              ["from", "开始时间 · HKT"],
              ["to", "结束时间 · HKT"],
            ].map(([k, label]) => (
              <Field key={k} label={label}>
                <input
                  type="datetime-local"
                  value={draft[k as "from" | "to"]}
                  onChange={(e) => D({ ...draft, [k]: e.target.value })}
                />
              </Field>
            ))}
          </div>
          <div className="row-actions">
            <button className="primary" disabled={data.loading}>
              筛选
            </button>
            <button
              type="button"
              className="secondary"
              onClick={() => {
                D(empty);
                F(empty);
                C([null]);
                E("");
              }}
            >
              清空筛选
            </button>
          </div>
        </form>
      </section>
      <section className="card">
        <div className="card-heading">
          <h2>访问记录</h2>
          <span className="muted">按分钟合并 · 保留 7 天</span>
        </div>
        <p className="muted">
          待写入 {data.data?.queued ?? 0} 条 · 本次启动丢弃{" "}
          {data.data?.dropped ?? 0} 次
          {data.data?.last_flush
            ? ` · 最近写入 ${time(data.data.last_flush)}`
            : ""}
        </p>
        <div className="doh-monitor-table">
          <table>
            <thead>
              <tr>
                {[
                  "分钟 · HKT",
                  "用户 / 邮箱",
                  "来源 IP",
                  "UA",
                  "查询",
                  "结果",
                  "次数",
                ].map((x) => (
                  <th key={x}>{x}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((r) => (
                <tr key={r.id}>
                  <td>{time(r.bucket)}</td>
                  <td>
                    <b>{r.user_name || "未识别用户"}</b>
                    <small>{r.email || "—"}</small>
                  </td>
                  <td>
                    <IpDetails
                      ip={r.client_ip}
                      country={r.country}
                      location={r.location}
                    />
                  </td>
                  <td className="doh-wrap-cell">
                    {r.user_agent || "（空 UA）"}
                  </td>
                  <td className="doh-wrap-cell">
                    {r.qname || "—"}
                    <small>{r.qtype || "未解析"}</small>
                  </td>
                  <td>
                    <span
                      className={
                        "badge " + (r.outcome === "success" ? "good" : "danger")
                      }
                    >
                      {outcomes[r.outcome] || r.outcome}
                    </span>
                    {r.blocked_by && (
                      <small>
                        {firewallReasons[r.blocked_by] || r.blocked_by}
                      </small>
                    )}
                  </td>
                  <td>{r.hits}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {!rows.length && (
          <p className="empty">
            {data.loading ? "正在加载…" : "没有符合条件的访问记录"}
          </p>
        )}
        <Pager
          cursor={cursor}
          setCursor={C}
          rows={rows}
          more={!!data.data?.has_more}
          size={size}
          setSize={S}
          busy={data.loading}
        />
      </section>
    </>
  );
}
function RuleEditor({
  rule,
  close,
  done,
}: {
  rule: Row | null;
  close: () => void;
  done: () => void;
}) {
  const [f, F] = useState<Row>(
      rule ?? {
        name: "",
        kind: "distinct_ips",
        window_minutes: 10,
        threshold: 10,
        action: "alert",
        enabled: true,
      },
    ),
    [error, E] = useState(""),
    [busy, B] = useState(false);
  return (
    <Modal
      title={rule ? "编辑告警规则" : "添加告警规则"}
      close={() => !busy && close()}
    >
      <form
        className="stack-form"
        onSubmit={async (e) => {
          e.preventDefault();
          if (busy) return;
          B(true);
          E("");
          try {
            await api(
              "/admin/doh/rules" + (rule ? "/" + rule.id : ""),
              rule ? "PUT" : "POST",
              {
                name: f.name,
                kind: f.kind,
                window_minutes: Number(f.window_minutes),
                threshold: Number(f.threshold),
                action: f.action,
                enabled: f.enabled,
                version: rule?.version ?? null,
              },
            );
            done();
          } catch (e) {
            E((e as Error).message);
          } finally {
            B(false);
          }
        }}
      >
        <Notice text={error} />
        <Field label="规则名称">
          <input
            required
            maxLength={80}
            disabled={busy}
            value={f.name}
            onChange={(e) => F({ ...f, name: e.target.value })}
          />
        </Field>
        <Field label="异常类型">
          <select
            aria-label="异常类型"
            disabled={busy}
            value={f.kind}
            onChange={(e) => F({ ...f, kind: e.target.value })}
          >
            {Object.entries(kinds).map(([k, v]) => (
              <option key={k} value={k}>
                {v}
              </option>
            ))}
          </select>
        </Field>
        <div className="doh-filter-grid">
          <Field label="统计窗口（分钟）">
            <input
              type="number"
              required
              min={1}
              max={1440}
              disabled={busy}
              value={f.window_minutes}
              onChange={(e) => F({ ...f, window_minutes: e.target.value })}
            />
          </Field>
          <Field label="触发阈值（超过时告警）">
            <input
              type="number"
              required
              min={1}
              max={1000000000}
              disabled={busy}
              value={f.threshold}
              onChange={(e) => F({ ...f, threshold: e.target.value })}
            />
          </Field>
        </div>
        <Field label="自动处理方式">
          <select
            aria-label="自动处理方式"
            disabled={busy}
            value={f.action}
            onChange={(e) => F({ ...f, action: e.target.value })}
          >
            {["alert", "freeze", "disable_user"].map((k) => (
              <option key={k} value={k}>
                {actions[k]}
              </option>
            ))}
          </select>
        </Field>
        {f.action !== "alert" && (
          <p className="notice">
            {f.action === "freeze"
              ? "触发后冻结该用户的订阅、DoH 和节点授权。"
              : "触发后停用账户并冻结订阅，用户将无法登录。"}{" "}
            管理员账户仅告警，需人工处理。
          </p>
        )}
        <Toggle
          label="启用规则"
          on={f.enabled}
          set={(v) => !busy && F({ ...f, enabled: v })}
        />
        <p className="muted">
          保存后每分钟检查一次，也可在列表立即检查。空 UA 按一种 UA
          统计，不单独判定为异常。
        </p>
        <div className="row-actions">
          <button className="primary" disabled={busy}>
            {busy ? "保存中…" : "保存规则"}
          </button>
          <button
            type="button"
            className="secondary"
            disabled={busy}
            onClick={close}
          >
            取消
          </button>
        </div>
      </form>
    </Modal>
  );
}
function AlertAction({
  item,
  removeRule,
  close,
  done,
}: {
  item: Row;
  removeRule?: boolean;
  close: () => void;
  done: () => void;
}) {
  const [action, A] = useState("resolve"),
    [hours, H] = useState(24),
    [error, E] = useState(""),
    [busy, B] = useState(false);
  return (
    <Modal
      title={removeRule ? "删除告警规则" : "处理异常告警"}
      close={() => !busy && close()}
    >
      <form
        className="stack-form"
        onSubmit={async (e) => {
          e.preventDefault();
          if (busy) return;
          B(true);
          E("");
          try {
            await api(
              removeRule
                ? `/admin/doh/rules/${item.id}`
                : `/admin/doh/alerts/${item.id}/handle`,
              removeRule ? "DELETE" : "POST",
              removeRule
                ? { version: item.version }
                : {
                    action,
                    version: item.version,
                    hours: action === "ignore" ? hours : null,
                  },
            );
            done();
          } catch (e) {
            E((e as Error).message);
          } finally {
            B(false);
          }
        }}
      >
        <Notice text={error} />
        <p className="doh-record-preview">
          {removeRule
            ? item.name
            : `${item.user_name || "用户"} · ${item.email || "已删除账户"}`}
        </p>
        {removeRule ? (
          <p>确认删除规则？已产生的告警和处理记录会保留。</p>
        ) : (
          <>
            <p>
              {item.rule_name} · 观测值 {item.value} / 阈值 {item.threshold}
            </p>
            <Field label="处理方式">
              <select
                aria-label="处理方式"
                value={action}
                disabled={busy}
                onChange={(e) => A(e.target.value)}
              >
                {["resolve", "ignore", "freeze", "disable_user"].map((k) => (
                  <option key={k} value={k}>
                    {actions[k]}
                  </option>
                ))}
              </select>
            </Field>
            {action === "ignore" && (
              <Field label="忽略时长（小时）">
                <input
                  required
                  type="number"
                  min={1}
                  max={720}
                  value={hours}
                  disabled={busy}
                  onChange={(e) => H(Number(e.target.value))}
                />
              </Field>
            )}
            <p className="muted">
              {action === "resolve"
                ? "仅更新告警状态，不会自动解除冻结或启用账户。"
                : action === "ignore"
                  ? "忽略期内不重复处置，之后仅评估处理后产生的新记录。"
                  : action === "freeze"
                    ? "用户仍可登录联系管理员，订阅与 DoH 授权将冻结。"
                    : "账户将停用并退出登录，同时冻结订阅与 DoH 授权。"}
            </p>
          </>
        )}
        <div className="row-actions">
          <button
            className={
              removeRule || ["freeze", "disable_user"].includes(action)
                ? "danger"
                : "primary"
            }
            disabled={busy}
          >
            {busy ? "处理中…" : removeRule ? "确认删除" : "确认处理"}
          </button>
          <button
            type="button"
            className="secondary"
            disabled={busy}
            onClick={close}
          >
            取消
          </button>
        </div>
      </form>
    </Modal>
  );
}
export function DohAlertsPage() {
  const rules = useRemote<{ items: Row[] }>("/admin/doh/rules"),
    [editor, E] = useState<Row | null | undefined>(undefined),
    [remove, R] = useState<Row | null>(null),
    [handle, H] = useState<Row | null>(null),
    [evidence, EV] = useState<Row | null>(null),
    [message, M] = useState(""),
    [error, X] = useState(""),
    [busy, B] = useState(false);
  const [draft, D] = useState({ user: "", state: "open", rule_id: "" }),
    [f, F] = useState(draft),
    [cursor, C] = useState<(number | null)[]>([null]),
    [size, S] = useState(50);
  const q = new URLSearchParams({ limit: String(size), ...f });
  if (cursor.at(-1)) q.set("before", String(cursor.at(-1)));
  if (!f.rule_id) q.delete("rule_id");
  const alerts = useRemote<{ items: Row[]; has_more: boolean }>(
      "/admin/doh/alerts?" + q,
    ),
    rows = alerts.data?.items ?? [];
  function refresh() {
    C([null]);
    rules.refresh();
    alerts.refresh();
  }
  return (
    <>
      <PageHeading title="DoH 异常告警">
        <button
          className="secondary"
          disabled={busy || alerts.loading}
          onClick={refresh}
        >
          刷新
        </button>
        <button
          className="secondary"
          disabled={busy}
          onClick={async () => {
            B(true);
            X("");
            M("");
            try {
              await api("/admin/doh/alerts/check", "POST", {});
              refresh();
              M("规则检查完成");
            } catch (e) {
              X((e as Error).message);
            } finally {
              B(false);
            }
          }}
        >
          {busy ? "检查中…" : "立即检查"}
        </button>
      </PageHeading>
      <Notice text={error || rules.error || alerts.error} />
      <Message text={message} good />
      <section className="card">
        <div className="card-heading">
          <h2>异常规则</h2>
          <button className="primary" onClick={() => E(null)}>
            添加规则
          </button>
        </div>
        <div className="doh-monitor-table">
          <table>
            <thead>
              <tr>
                {[
                  "规则",
                  "类型",
                  "窗口",
                  "阈值",
                  "处理方式",
                  "状态",
                  "操作",
                ].map((x) => (
                  <th key={x}>{x}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rules.data?.items.map((r) => (
                <tr key={r.id}>
                  <td className="doh-wrap-cell">{r.name}</td>
                  <td>{kinds[r.kind]}</td>
                  <td>{r.window_minutes} 分钟</td>
                  <td>&gt; {r.threshold}</td>
                  <td>{actions[r.action]}</td>
                  <td>
                    <span
                      className={"badge " + (r.enabled ? "good" : "danger")}
                    >
                      {r.enabled ? "启用" : "停用"}
                    </span>
                  </td>
                  <td>
                    <div className="row-actions">
                      <button className="secondary" onClick={() => E(r)}>
                        编辑
                      </button>
                      <button className="danger" onClick={() => R(r)}>
                        删除
                      </button>
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {!rules.data?.items.length && <p className="empty">尚未配置告警规则</p>}
      </section>
      <section className="card settings-card">
        <h2>告警记录</h2>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            F(draft);
            C([null]);
          }}
        >
          <div className="doh-filter-grid">
            <Field label="用户名 / 邮箱">
              <input
                value={draft.user}
                maxLength={254}
                onChange={(e) => D({ ...draft, user: e.target.value })}
              />
            </Field>
            <Field label="告警状态">
              <select
                aria-label="告警状态"
                value={draft.state}
                onChange={(e) => D({ ...draft, state: e.target.value })}
              >
                <option value="">全部状态</option>
                {Object.entries(states).map(([k, v]) => (
                  <option key={k} value={k}>
                    {v}
                  </option>
                ))}
              </select>
            </Field>
            <Field label="告警规则">
              <select
                aria-label="告警规则"
                value={draft.rule_id}
                onChange={(e) => D({ ...draft, rule_id: e.target.value })}
              >
                <option value="">全部规则（含已删除）</option>
                {rules.data?.items.map((r) => (
                  <option key={r.id} value={r.id}>
                    {r.name}
                  </option>
                ))}
              </select>
            </Field>
          </div>
          <div className="row-actions">
            <button className="primary" disabled={alerts.loading}>
              筛选
            </button>
            <button
              type="button"
              className="secondary"
              onClick={() => {
                const v = { user: "", state: "", rule_id: "" };
                D(v);
                F(v);
                C([null]);
              }}
            >
              清空筛选
            </button>
          </div>
        </form>
        <div className="doh-monitor-table">
          <table>
            <thead>
              <tr>
                {[
                  "发现时间 · HKT",
                  "用户",
                  "规则",
                  "观测 / 阈值",
                  "状态",
                  "处理结果",
                  "操作",
                ].map((x) => (
                  <th key={x}>{x}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((a) => (
                <tr key={a.id}>
                  <td>{time(a.first_seen)}</td>
                  <td className="doh-wrap-cell">
                    {a.user_name || "已删除用户"}
                    <small>{a.email}</small>
                    {a.subscription_frozen && (
                      <span className="badge danger">订阅冻结</span>
                    )}
                  </td>
                  <td className="doh-wrap-cell">
                    {a.rule_name}
                    <small>
                      {kinds[a.kind]} · {a.window_minutes} 分钟
                    </small>
                  </td>
                  <td>
                    {a.value} / {a.threshold}
                  </td>
                  <td>{states[a.state]}</td>
                  <td className="doh-wrap-cell">
                    {actions[a.action] || "—"}
                    <small>{a.note}</small>
                    {a.ignore_until && (
                      <small>忽略至 {time(a.ignore_until)}</small>
                    )}
                  </td>
                  <td>
                    <div className="row-actions">
                      <button className="secondary" onClick={() => EV(a)}>
                        证据详情
                      </button>
                      {a.state === "open" && (
                        <button className="secondary" onClick={() => H(a)}>
                          处理
                        </button>
                      )}
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {!rows.length && (
          <p className="empty">
            {alerts.loading ? "正在加载…" : "没有符合条件的告警"}
          </p>
        )}
        <Pager
          cursor={cursor}
          setCursor={C}
          rows={rows}
          more={!!alerts.data?.has_more}
          size={size}
          setSize={S}
          busy={alerts.loading}
        />
      </section>
      {evidence && (
        <DohEvidence
          key={evidence.id}
          item={evidence}
          outcomes={outcomes}
          close={() => {
            EV(null);
            alerts.refresh();
          }}
        />
      )}
      {editor !== undefined && (
        <RuleEditor
          rule={editor}
          close={() => E(undefined)}
          done={() => {
            E(undefined);
            refresh();
            M("规则已保存，将在下一轮检查时生效");
          }}
        />
      )}
      {remove && (
        <AlertAction
          item={remove}
          removeRule
          close={() => R(null)}
          done={() => {
            R(null);
            refresh();
            M("规则已删除");
          }}
        />
      )}
      {handle && (
        <AlertAction
          item={handle}
          close={() => H(null)}
          done={() => {
            H(null);
            refresh();
            M("告警已处理");
          }}
        />
      )}
    </>
  );
}
export type DohOverview = {
  enabled: boolean;
  ready: boolean;
  today: { queries: number; successes: number; dropped: number };
  trend: { time: string; queries: number; successes: number }[];
  open_alerts: number;
  queued: number;
  last_flush: number;
  last_evaluation: number;
};
export function DohTrend({ data }: { data: DohOverview | null }) {
  const points = data?.trend ?? [],
    max = Math.max(1, ...points.map((v) => v.queries));
  const line = (key: "queries" | "successes") =>
    points
      .map((v, i) => `${24 + (i * 552) / 23},${150 - (v[key] / max) * 120}`)
      .join(" ");
  return (
    <section className="card growth-card">
      <div className="card-heading">
        <div>
          <h2>DoH 解析请求趋势</h2>
          <p>查询总数与成功次数 · 最近 24 小时</p>
        </div>
      </div>
      {data ? (
        <>
          <div className="chart-summary">
            <strong>
              {points.reduce((n, p) => n + p.queries, 0).toLocaleString()}
            </strong>
            <span>24 小时查询</span>
          </div>
          <div className="chart">
            <svg
              viewBox="0 0 600 190"
              role="img"
              aria-label="DoH 24 小时查询趋势"
            >
              {[0, 1, 2, 3, 4].map((i) => (
                <line
                  key={i}
                  x1="24"
                  x2="576"
                  y1={150 - i * 30}
                  y2={150 - i * 30}
                  stroke="var(--line)"
                />
              ))}
              <polyline
                points={line("queries")}
                fill="none"
                stroke="var(--accent)"
                strokeWidth="3"
              />
              <polyline
                points={line("successes")}
                fill="none"
                stroke="#16a085"
                strokeWidth="2"
              />
              {points.map((v, i) => (
                <circle
                  key={v.time}
                  cx={24 + (i * 552) / 23}
                  cy={150 - (v.queries / max) * 120}
                  r="5"
                  fill="var(--accent)"
                >
                  <title>
                    {time(v.time)}：查询 {v.queries} 次，成功 {v.successes} 次
                  </title>
                </circle>
              ))}
              {points
                .filter((_, i) => i % 6 === 0 || i === 23)
                .map((v) => (
                  <text
                    key={v.time}
                    x={24 + (points.indexOf(v) * 552) / 23}
                    y="179"
                    textAnchor="middle"
                    fontSize="11"
                    fill="var(--muted)"
                  >
                    {new Intl.DateTimeFormat("zh-CN", {
                      timeZone: "Asia/Hong_Kong",
                      hour: "2-digit",
                      hour12: false,
                    }).format(new Date(v.time))}
                  </text>
                ))}
            </svg>
          </div>
          <div className="doh-chart-legend">
            <span>● 查询总数</span>
            <span>● 成功次数</span>
            <small>HKT · 每小时聚合</small>
          </div>
        </>
      ) : (
        <p className="empty">正在加载…</p>
      )}
    </section>
  );
}
export function useDohOverview(enabled: boolean, revision: number) {
  const [data, D] = useState<DohOverview | null>(null),
    [error, E] = useState("");
  useEffect(() => {
    let active = true,
      running = false;
    D(null);
    E("");
    if (!enabled) return;
    const load = async () => {
      if (running) return;
      running = true;
      try {
        const next = await api<DohOverview>("/admin/doh/overview");
        if (active) {
          D(next.enabled ? next : null);
          E("");
        }
      } catch (e) {
        if (active) E((e as Error).message);
      } finally {
        running = false;
      }
    };
    void load();
    const timer = setInterval(load, 30000);
    return () => {
      active = false;
      clearInterval(timer);
    };
  }, [enabled, revision]);
  return { data, error };
}
