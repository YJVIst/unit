import { MeteredProtection, type Protection } from "./metered-protection";
import { storePrices } from "./plan-prices";
import { AlertCircle, ArrowUpRight, Network, X } from "lucide-react";
import React, {
  createContext,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { PurchaseModal, SubscriptionClients } from "./operations";
import { PageSize } from "./pagination";
import { formatTime } from "./time";
type Request = <T>(path: string, method?: string, body?: unknown) => Promise<T>;
export const Context = createContext<Request>(async () => {
  throw Error("API unavailable");
});
export function NetworkProvider({
  request,
  children,
}: {
  request: Request;
  children: ReactNode;
}) {
  return <Context.Provider value={request}>{children}</Context.Provider>;
}
export function useData<T>(path: string, poll = false, search?: string) {
  const request = useContext(Context),
    [data, set] = useState<T | null>(null),
    [error, err] = useState(""),
    [tick, bump] = useState(0);
  useEffect(() => {
    let alive = true;
    let running = false;
    if (search !== undefined) {
      set(null);
      err("");
    }
    const load = () => {
      if (running) return;
      running = true;
      const response = search === undefined
        ? request<T>(path)
        : request<T>(path, "POST", { q: search });
      return response
        .then((d) => {
          if (alive) {
            set(d);
            err("");
          }
        })
        .catch((e) => {
          if (alive) err(e.message);
        })
        .finally(() => {
          running = false;
        });
    };
    load();
    const timer = poll ? setInterval(load, 5000) : undefined;
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [path, request, tick, poll, search]);
  return { data, error, refresh: () => bump((v) => v + 1) };
}
export function useUserSearch<T>(
  scope: "admin" | "support",
  query: string,
  filters = "",
  poll = false,
) {
  const keyword = query.trim();
  const path = "/" + scope + "/users" + (keyword ? "/search" : "") + filters;
  return useData<T>(path, poll, keyword || undefined);
}
export function Message({
  text,
  good = false,
}: {
  text: string;
  good?: boolean;
}) {
  return text ? (
    <div
      className={good ? "success-note" : "error-note"}
      role={good ? "status" : "alert"}
    >
      <AlertCircle size={16} />
      {text}
    </div>
  ) : null;
}
export function Heading({
  title,
  sub,
  children,
}: {
  title: string;
  sub?: string;
  children?: ReactNode;
}) {
  return (
    <div className="page-heading">
      <div>
        <h1>{title}</h1>
        {sub && <p>{sub}</p>}
      </div>
      <div className="heading-actions">{children}</div>
    </div>
  );
}
export function Field({
  label,
  children,
  hint,
}: {
  label: string;
  children: ReactNode;
  hint?: string;
}) {
  return (
    <label className="field">
      <span>{label}</span>
      {React.Children.map(children, (child) =>
        React.isValidElement<Record<string, unknown>>(child) &&
        typeof child.type === "string" &&
        ["input", "select", "textarea"].includes(child.type)
          ? React.cloneElement(child, {
              "aria-label": label + (child.props.type === "file" ? "文件" : ""),
            })
          : child,
      )}
      {hint && <small>{hint}</small>}
    </label>
  );
}
export function Modal({
  title,
  close,
  children,
}: {
  title: string;
  close: () => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    ref.current?.showModal();
    return () => ref.current?.close();
  }, []);
  return (
    <dialog
      className="network-dialog"
      ref={ref}
      onCancel={(e) => {
        e.preventDefault();
        close();
      }}
    >
      <div className="dialog-heading">
        <h2>{title}</h2>
        <button
          type="button"
          className="icon-btn"
          aria-label="关闭"
          onClick={close}
        >
          <X size={20} />
        </button>
      </div>
      <div className="network-dialog-body">{children}</div>
    </dialog>
  );
}
export function Toggle({
  disabled = false,
  label,
  on,
  set,
  hint,
}: {
  label: string;
  on: boolean;
  set: (v: boolean) => void;
  disabled?: boolean;
  hint?: string;
}) {
  return (
    <div className="toggle-row">
      <div>
        <b>{label}</b>
        {hint && <p>{hint}</p>}
      </div>
      <button
        type="button"
        role="switch"
        disabled={disabled}
        aria-label={label}
        aria-checked={on}
        className={"toggle " + (on ? "on" : "")}
        onClick={() => set(!on)}
      >
        <span />
      </button>
    </div>
  );
}
export function Actions({
  busy,
  close,
  label = "保存",
}: {
  busy: boolean;
  close: () => void;
  label?: string;
}) {
  return (
    <div className="dialog-actions">
      <button type="button" className="secondary" onClick={close}>
        取消
      </button>
      <button className="primary" disabled={busy}>
        {busy ? "正在处理…" : label}
      </button>
    </div>
  );
}
export const bytes = (n: number) =>
  n >= 1073741824
    ? (n / 1073741824).toFixed(2) + " GB"
    : n >= 1048576
      ? (n / 1048576).toFixed(2) + " MB"
      : n >= 1024
        ? (n / 1024).toFixed(1) + " KB"
        : n + " B";
export const stamp = (s: string | null) => (s ? formatTime(s) : "尚未连接");
type Plan = {
  active_users?: number;
  listed: boolean;
  version: number;
  apply_existing?: boolean;
  id: number;
  device_limit: number;
  prices: Record<string, number | null>;
  name: string;
  description: string;
  price_cents: number;
  traffic_bytes: number;
  enabled: boolean;
};
type Grant = {
  metered_rate: number;
  metered_min: number;
  metered_paused: boolean;
  metered_limit?: "daily" | "monthly" | "";
  plan_id: number;
  prices: Record<string, number>;
  next_reset_at: string;
  one_time: boolean;
  renewals_paused: boolean;
  id: number;
  user_id: number;
  user_name: string;
  email: string;
  plan_name: string;
  quota_bytes: number;
  upload: number;
  download: number;
  expires_at: string;
  enabled: boolean;
  plan_enabled: boolean;
  user_enabled: boolean;
};
type Subscription = {
  protection?: Protection | null;
  frozen?: boolean;
  private_doh?: { enabled: boolean; status?: string; url?: string };
  grant: Grant | null;
  url: string | null;
  allow_rotate: boolean;
  nodes: {
    id: number;
    name: string;
    online: boolean;
    protocol: string;
    multiplier: number;
  }[];
  plans: Plan[];
};
export function SubscriptionSummary() {
  const data = useData<Subscription>("/subscription", true);
  return (
    <section className="card service-placeholder">
      <div className="section-title">
        <Network size={21} />
        <div>
          <h2>我的服务</h2>
          <p>
            {data.data?.frozen
              ? "订阅已冻结"
              : data.data?.grant?.plan_name || "尚未开通套餐"}
          </p>
        </div>
      </div>
      <div className="subscription-summary">
        <Message text={data.error} />
        {data.data?.frozen ? (
          <p>该订阅已经冻结，请联系管理员。</p>
        ) : data.data?.grant ? (
          <>
            <strong>
              {bytes(data.data.grant.upload + data.data.grant.download)}{" "}
              <small>
                {data.data.grant.metered_rate
                  ? "已计量"
                  : "/ " + bytes(data.data.grant.quota_bytes)}
              </small>
            </strong>
            <p>
              {data.data.nodes.length} 个授权节点 ·{" "}
              {data.data.grant.metered_rate
                ? grantState(data.data.grant)
                : data.data.grant.one_time
                  ? "一次性流量 · 无到期时间"
                  : stamp(data.data.grant.expires_at) + " 到期"}
            </p>
          </>
        ) : (
          <p>开通套餐后，即可在我的订阅中获取节点配置。</p>
        )}
        <a className="primary" href="/app/subscription">
          查看我的订阅
          <ArrowUpRight size={17} />
        </a>
      </div>
    </section>
  );
}
export function SubscriptionPage() {
  const api = useContext(Context),
    data = useData<Subscription>("/subscription", true),
    [purchase, P] = useState<string | null>(null),
    [rotate, setRotate] = useState(false),
    [stop, setStop] = useState<number | null>(null),
    [stopError, setStopError] = useState(""),
    [stopping, setStopping] = useState(false),
    [message, setMessage] = useState("");
  const d = data.data,
    g = d?.grant;
  if (d?.frozen)
    return (
      <>
        <Heading title="我的订阅" />
        <section className="card">
          <p>该订阅已经冻结，请联系管理员。</p>
        </section>
      </>
    );
  return (
    <>
      <Heading title="我的订阅" />
      {stop !== null && (
        <Modal
          title="停止按量套餐"
          close={() => {
            if (!stopping) setStop(null);
          }}
        >
          <p>确认后将撤销节点授权，已使用的流量仍按原单价结算。</p>
          <Message text={stopError} />
          <button
            className="primary"
            disabled={stopping}
            onClick={async () => {
              setStopping(true);
              setStopError("");
              try {
                await api("/subscription/metered", "POST", {
                  expected_grant: stop,
                });
                setStop(null);
                data.refresh();
              } catch (e) {
                setStopError((e as Error).message);
              } finally {
                setStopping(false);
              }
            }}
          >
            确认停止
          </button>
        </Modal>
      )}
      <Message text={data.error} />
      <Message text={message} good />
      {d && (
        <>
          <section className="card subscription-card">
            <div className="card-heading">
              <div className="subscription-plan-details">
                <div className="subscription-plan-heading">
                  <h2>{g?.plan_name || "尚未开通套餐"}</h2>
                  <span className="metric-icon blue">
                    <Network size={20} />
                  </span>
                </div>
                <p>
                  {g
                    ? g.metered_rate
                      ? "按流量计费 · ¥" +
                        (g.metered_rate / 100).toFixed(2) +
                        " / GB"
                      : g.one_time
                        ? "一次性流量 · 无到期时间"
                        : "有效期至 " + stamp(g.expires_at)
                    : "请联系管理员开通套餐后使用节点。"}
                </p>
                {g && (
                  <span
                    className={
                      "badge " +
                      (grantState(g) === "使用中" ? "green" : "neutral")
                    }
                  >
                    {grantState(g)}
                  </span>
                )}
              </div>
            </div>
            {g && (
              <div className="subscription-usage">
                <strong>
                  {bytes(g.upload + g.download)}{" "}
                  <small>
                    {g.metered_rate ? "已计量" : "/ " + bytes(g.quota_bytes)}
                  </small>
                </strong>
                {!g.metered_rate && (
                  <progress
                    max={g.quota_bytes}
                    value={Math.min(g.quota_bytes, g.upload + g.download)}
                  />
                )}
                <p>
                  上传 {bytes(g.upload)} · 下载 {bytes(g.download)} ·{" "}
                  {d.nodes.length} 个授权节点
                </p>
              </div>
            )}
            {g && g.metered_rate > 0 && (
              <div className="subscription-renew">
                <p>
                  流量费累计满 ¥1 合并扣款。余额不足 ¥1
                  时可继续使用，用尽后立即结清并暂停节点。钱包达到 ¥
                  {(g.metered_min / 100).toFixed(2)}{" "}
                  后且未达到消费上限时自动恢复。
                </p>
                <div className="row-actions">
                  <a className="secondary" href="/app/wallet">
                    前往钱包
                  </a>
                  <button
                    className="text-button danger-text"
                    onClick={() => setStop(g.id)}
                  >
                    停止按量套餐
                  </button>
                </div>
              </div>
            )}
            {g && !g.metered_rate && (
              <div className="subscription-renew">
                <p>
                  {g.one_time ? (
                    "流量用尽后停止服务，可购买重置流量。"
                  ) : (
                    <>下次流量重置：{stamp(g.next_reset_at)}（续费不清零）</>
                  )}
                </p>
                <div className="row-actions">
                  {!g.one_time && (
                    <button
                      className="primary"
                      disabled={
                        g.renewals_paused || !Object.entries(g.prices || {}).some(
                          ([k, v]) => k !== "reset" && v != null,
                        )
                      }
                      onClick={() => P("")}
                    >
                      {g.renewals_paused ? "已暂停续费" : "续费订阅"}
                    </button>
                  )}
                  <button
                    className="secondary"
                    disabled={g.prices?.reset == null}
                    onClick={() => P("reset")}
                  >
                    重置流量
                  </button>
                </div>
              </div>
            )}
            {d.url && (
              <div className="subscription-links">
                <SubscriptionClients url={d.url} doh={d.private_doh} />
                <button
                  className="text-button danger-text"
                  disabled={!d.allow_rotate}
                  onClick={() => setRotate(true)}
                >
                  重置订阅链接与节点密码
                </button>
              </div>
            )}
          </section>
          {g && g.metered_rate > 0 && d?.protection && (
            <MeteredProtection
              key={g.id}
              grant={g.id}
              data={d.protection}
              limit={g.metered_limit}
              refresh={() => {
                setMessage("消费保护设置已保存");
                data.refresh();
              }}
            />
          )}
          <section className="card network-node-list">
            <div className="card-heading">
              <div>
                <h2>授权节点</h2>
              </div>
            </div>
            <div className="table-scroll">
              <table>
                <thead>
                  <tr>
                    <th>节点</th>
                    <th>在线状态</th>
                    <th>协议</th>
                    <th>流量倍率</th>
                  </tr>
                </thead>
                <tbody>
                  {d.nodes.map((n) => (
                    <tr key={n.id}>
                      <td>{n.name}</td>
                      <td>
                        <span
                          className={
                            "badge " + (n.online ? "green" : "neutral")
                          }
                        >
                          {n.online ? "在线" : "离线"}
                        </span>
                      </td>
                      <td>
                        <span className="badge blue">{n.protocol}</span>
                      </td>
                      <td>{n.multiplier} 倍</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
            {!d.nodes.length && (
              <div className="empty">
                <Network size={28} />
                <p>暂无可用的套餐节点，请检查套餐状态或联系管理员。</p>
              </div>
            )}
          </section>
        </>
      )}
      {purchase !== null && g && (
        <PurchaseModal
          plan={{
            id: g.plan_id,
            name: g.plan_name,
            prices: storePrices(g.prices, g.plan_id, g, g.renewals_paused),
            one_time: g.one_time,
          }}
          cycle={purchase}
          close={() => P(null)}
          done={(id) => {
            history.pushState({}, "", "/app/checkout?id=" + id);
            window.dispatchEvent(new PopStateEvent("popstate"));
          }}
        />
      )}
      {rotate && (
        <Confirm
          title="重置订阅和节点密码"
          text={
            d?.private_doh?.enabled
              ? "旧订阅链接、节点密码和私有 DoH 密钥将失效。新 DoH 密钥同步完成后，请在所有设备重新导入订阅。"
              : "旧订阅链接及所有节点的旧密码将失效。重置后请重新导入订阅，所有设备都需要更新配置。"
          }
          run={() => api("/subscription/rotate", "POST", {})}
          close={() => setRotate(false)}
          done={() => {
            setRotate(false);
            data.refresh();
            setMessage("已重置，请重新导入新的订阅");
          }}
        />
      )}
    </>
  );
}

export function ListPager({
  page,
  total,
  change,
  size = 24,
  onSize,
}: {
  page: number;
  total: number;
  change: (p: number) => void;
  size?: number;
  onSize?: (n: number) => void;
}) {
  const pages = Math.max(1, Math.ceil(total / size));
  return (
    <div className="pagination">
      <span>
        共 {total} 条 · 第 {page} / {pages} 页
      </span>
      <div className="row-actions">
        {onSize && <PageSize size={size} change={onSize} />}
        <button
          className="secondary"
          disabled={page <= 1}
          onClick={() => change(page - 1)}
        >
          上一页
        </button>
        <button
          className="secondary"
          disabled={page >= pages}
          onClick={() => change(page + 1)}
        >
          下一页
        </button>
      </div>
    </div>
  );
}
function Confirm({
  title,
  text,
  run,
  close,
  done,
}: {
  title: string;
  text: string;
  run: () => Promise<unknown>;
  close: () => void;
  done: () => void;
}) {
  const [error, setError] = useState(""),
    [busy, setBusy] = useState(false);
  return (
    <Modal title={title} close={close}>
      <p className="dialog-description network-description">{text}</p>
      <Message text={error} />
      <form
        onSubmit={async (e) => {
          e.preventDefault();
          setBusy(true);
          try {
            await run();
            done();
          } catch (e) {
            setError((e as Error).message);
          } finally {
            setBusy(false);
          }
        }}
      >
        <Actions busy={busy} close={close} label="确认操作" />
      </form>
    </Modal>
  );
}
const grantState = (g: Grant) =>
  !g.enabled
    ? "已撤销"
    : !g.plan_enabled || g.user_enabled === false
      ? "已暂停"
      : !g.one_time && new Date(g.expires_at).getTime() <= Date.now()
        ? "已过期"
        : g.metered_rate
          ? g.metered_paused
            ? g.metered_limit === "monthly"
              ? "达到月上限，已暂停"
              : g.metered_limit === "daily"
                ? "达到日上限，已暂停"
                : "余额不足，已暂停"
            : "使用中"
          : g.upload + g.download >= g.quota_bytes
            ? "流量用尽"
            : "使用中";
