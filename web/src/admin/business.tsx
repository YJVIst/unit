import { BuiltinDohSettings } from "./doh";
import { Copy, Gift, Mail, Plus, ShoppingBag, Wallet, X } from "lucide-react";
import React, { useContext, useEffect, useRef, useState } from "react";
import {
  Actions,
  bytes,
  Context,
  Field,
  Heading,
  Message,
  Modal,
  stamp,
  Toggle,
  useData,
  useUserSearch,
} from "../network";
import { PageSize, usePageSize } from "../pagination";
import { fromLocalTime, localTime } from "../time";
import { oneTimeOnly, planCycles } from "../plan-prices";
import { DomainSettings } from "./domains";
import {
  MailTemplates,
  OperationsSettings,
  SubscriptionTemplates,
} from "./operations";
import { TelegramSettings } from "./telegram";
import { UserActionDialog, UserMenu } from "./user-actions";
import { ManualOrder } from "./wallet";
export { WalletPage } from "./wallet";
export const cycles: Record<string, string> = {
  ...planCycles,
  once: "一次性",
};
const defaultGrantExpiry = () =>
  localTime(new Date(Date.now() + 30 * 86400000).toISOString());
const money = (n: number) => "¥" + (n / 100).toFixed(2);
type Row = Record<string, any>;
function Pager({
  data,
  change,
  size,
  onSize,
}: {
  size?: number;
  onSize?: (n: number) => void;
  data: Row | null;
  change: (p: number) => void;
}) {
  return (
    data && (
      <div className="pager">
        <span>共 {data.total} 条</span>
        {onSize && <PageSize size={size || 20} change={onSize} />}
        <div>
          <button
            className="secondary"
            disabled={data.page <= 1}
            onClick={() => change(data.page - 1)}
          >
            上一页
          </button>
          <span>{data.page}</span>
          <button
            className="secondary"
            disabled={data.page * data.page_size >= data.total}
            onClick={() => change(data.page + 1)}
          >
            下一页
          </button>
        </div>
      </div>
    )
  );
}
function UserDrawer({
  id,
  close,
  done,
}: {
  id: number;
  close: () => void;
  done: () => void;
}) {
  const api = useContext(Context),
    data = useData<Row>("/admin/users/" + id),
    plans = useData<Row>("/admin/plans"),
    [f, set] = useState<Row | null>(null),
    [error, err] = useState(""),
    [busy, b] = useState(false);
  const [resetFactor, setResetFactor] = useState(false);
  const [adminPassword, setAdminPassword] = useState("");
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    ref.current?.showModal();
    return () => ref.current?.close();
  }, []);
  useEffect(() => {
    if (data.data) {
      const u = data.data,
        g = u.grant;
      set({
        ...u,
        password: "",
        inviter_email: u.inviter_email || "",
        balance: ((u.available_balance_cents ?? u.balance_cents) / 100).toFixed(2),
        device_limit: u.device_limit ?? "",
        commission: u.commission_bps == null ? "" : u.commission_bps / 100,
        plan_id: g?.plan_id || "",
        one_time: !!g?.one_time,
        quota: (g?.quota_bytes || 107374182400) / 1073741824,
        used: (g ? g.upload + g.download : 0) / 1073741824,
        expires: g?.expires_at ? localTime(g.expires_at) : defaultGrantExpiry(),
      });
    }
  }, [data.data]);
  const metered = !!(plans.data?.items.find((p: Row) => p.id === Number(f?.plan_id))?.metered_rate || (Number(f?.plan_id) === data.data?.grant?.plan_id && data.data?.grant?.metered_rate));
  const edit = (key: string, v: any) => set(f ? { ...f, [key]: v } : null);
  return (
    <dialog
      ref={ref}
      className="user-drawer"
      onCancel={(e) => {
        e.preventDefault();
        if (!busy) close();
      }}
    >
      <div className="drawer-head">
        <div>
          <h2>用户设置</h2>
          <p>{data.data?.email}</p>
        </div>
        <button
          className="icon-btn"
          aria-label="关闭用户设置"
          disabled={busy}
          onClick={close}
        >
          <X />
        </button>
      </div>
      <Message text={error || data.error} />
      {f && (
        <form
          className="stack-form"
          onSubmit={async (e) => {
            e.preventDefault();
            if (busy) return;
            b(true);
            err("");
            try {
              const original = data.data?.grant;
              const usedChanged =
                Number(f.used) !==
                (original
                  ? (original.upload + original.download) / 1073741824
                  : 0);
              await api("/admin/users/" + id, "PUT", {
                name: f.name,
                email: f.email,
                password: f.password,
                inviter_email: f.inviter_email,
                commission_bps:
                  f.commission === ""
                    ? null
                    : Math.round(Number(f.commission) * 100),
                expected_balance_cents: f.available_balance_cents ?? f.balance_cents,
                balance_cents: Math.round(Number(f.balance) * 100),
                enabled: f.enabled,
                subscription_frozen: !!f.subscription_frozen,
                role: f.role,
                device_limit:
                  f.device_limit === "" ? null : Number(f.device_limit),
                plan_id: f.plan_id ? Number(f.plan_id) : null,
                quota_bytes: !metered && f.plan_id
                  ? Math.round(Number(f.quota) * 1073741824)
                  : null,
                used_bytes: !metered && usedChanged
                  ? Math.round(Number(f.used) * 1073741824)
                  : null,
                expires_at:
                  f.plan_id && !metered && !f.one_time
                    ? original?.expires_at &&
                      f.expires === localTime(original.expires_at)
                      ? original.expires_at
                      : fromLocalTime(f.expires)
                    : null,
                one_time: !!f.plan_id && !!f.one_time,
                version: f.edit_version,
              });
              done();
            } catch (e) {
              err((e as Error).message);
            } finally {
              b(false);
            }
          }}
        >
          <div className="factor-admin-controls">
            <h3>二步验证：{f.two_factor_enabled ? "已启用" : "未启用"}</h3>
            {f.two_factor_enabled && !resetFactor && (
              <button
                type="button"
                className="secondary danger-text"
                onClick={() => setResetFactor(true)}
              >
                解除二步验证
              </button>
            )}
            {resetFactor && (
              <>
                <Field label="确认管理员密码">
                  <input
                    type="password"
                    autoComplete="current-password"
                    value={adminPassword}
                    onChange={(e) => setAdminPassword(e.target.value)}
                  />
                </Field>
                <p className="muted">
                  解除后将撤销该用户所有登录会话和备用码。
                </p>
                <button
                  type="button"
                  className="secondary danger-text"
                  disabled={busy || !adminPassword}
                  onClick={async () => {
                    b(true);
                    err("");
                    try {
                      await api(
                        `/admin/users/${id}/two-factor/disable`,
                        "POST",
                        { password: adminPassword },
                      );
                      setResetFactor(false);
                      setAdminPassword("");
                      data.refresh();
                    } catch (e) {
                      err((e as Error).message);
                    } finally {
                      b(false);
                    }
                  }}
                >
                  确认解除
                </button>
                <button
                  type="button"
                  className="text-button"
                  onClick={() => {
                    setResetFactor(false);
                    setAdminPassword("");
                  }}
                >
                  取消
                </button>
              </>
            )}
          </div>
          <h3>账户资料</h3>
          <div className="form-columns">
            <Field label="用户名">
              <input
                required
                minLength={2}
                maxLength={32}
                value={f.name}
                onChange={(e) => edit("name", e.target.value)}
              />
            </Field>
            <Field label="邮箱">
              <input
                required
                type="email"
                value={f.email}
                onChange={(e) => edit("email", e.target.value)}
              />
            </Field>
          </div>
          <Field
            label="新密码"
            hint="留空保留原密码，修改后撤销该用户的所有登录会话。"
          >
            <input
              type="password"
              autoComplete="new-password"
              minLength={12}
              maxLength={128}
              value={f.password}
              onChange={(e) => edit("password", e.target.value)}
            />
          </Field>
          <Field label="邀请人邮箱">
            <input
              type="email"
              value={f.inviter_email}
              onChange={(e) => edit("inviter_email", e.target.value)}
            />
          </Field>
          <Field
            label="AFF 推荐返利比例（%）"
            hint="留空跟随系统；0 表示不返利。设置的是该用户作为邀请人时的比例，对新创建的订单生效。"
          >
            <input
              type="number"
              min="0"
              max="100"
              step="0.01"
              placeholder="跟随系统"
              value={f.commission}
              onChange={(e) => edit("commission", e.target.value)}
            />
          </Field>
          <Field label="余额（元）" hint="余额调整会记录管理员及差额流水。">
            <input
              required
              type="number"
              min="0"
              max="1000000000"
              step="0.01"
              value={f.balance}
              onChange={(e) => edit("balance", e.target.value)}
            />
          </Field>
          <h3>套餐与使用额度</h3>
          <Field label="套餐计划">
            <select
              value={f.plan_id}
              onChange={(e) => {
                const p = plans.data?.items.find(
                  (p: Row) => p.id === Number(e.target.value),
                );
                const original = data.data?.grant;
                const grant = p && p.id === original?.plan_id ? original : null;
                set({
                  ...f,
                  plan_id: e.target.value,
                  quota:
                    (grant?.quota_bytes ?? p?.traffic_bytes ?? 0) / 1073741824,
                  used: grant
                    ? (grant.upload + grant.download) / 1073741824
                    : 0,
                  one_time: grant
                    ? grant.one_time
                    : !!p && oneTimeOnly(p.prices),
                  expires: grant?.expires_at
                    ? localTime(grant.expires_at)
                    : defaultGrantExpiry(),
                });
              }}
            >
              <option value="">无套餐 / 撤销现有授权</option>
              {plans.data?.items.map((p: Row) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                  {!p.enabled ? "（已停用）" : ""}
                </option>
              ))}
            </select>
          </Field>
          {metered && <p>按量套餐根据节点上报的用量，从钱包自动结算。</p>}
          {f.plan_id && !metered && (
            <>
              <div className="form-columns">
                <Field label="已用流量（GB）">
                  <input
                    required
                    type="number"
                    min="0"
                    step="any"
                    value={f.used}
                    onChange={(e) => edit("used", e.target.value)}
                  />
                </Field>
                <Field label="总套餐流量（GB）">
                  <input
                    required
                    type="number"
                    min={1 / 1073741824}
                    max="1048576"
                    step="any"
                    value={f.quota}
                    onChange={(e) => edit("quota", e.target.value)}
                  />
                </Field>
              </div>
              <Toggle
                label="一次性流量（无到期时间）"
                on={!!f.one_time}
                set={(v) => edit("one_time", v)}
              />
              {!f.one_time && (
                <Field label="到期时间">
                  <input
                    required
                    type="datetime-local"
                    value={f.expires}
                    onChange={(e) => edit("expires", e.target.value)}
                  />
                </Field>
              )}
            </>
          )}
          <Field
            label="设备限制"
            hint="留空跟随套餐；0 为不限。按跨节点去重的在线出口 IP 计算，状态有短暂延迟。"
          >
            <input
              type="number"
              min="0"
              max="10000"
              value={f.device_limit}
              onChange={(e) => edit("device_limit", e.target.value)}
            />
          </Field>
          <h3>权限与状态</h3>
          <Toggle
            label="冻结订阅"
            on={!!f.subscription_frozen}
            set={(v) => !busy && edit("subscription_frozen", v)}
            hint="冻结订阅、私有 DoH 与节点授权；用户仍可登录联系管理员。"
          />
          {data.data?.subscription_frozen && !f.subscription_frozen && (
            <p className="notice">
              解除冻结会重置订阅链接、节点密码和 DoH
              密钥，用户需要重新导入订阅。
            </p>
          )}

          <Toggle
            label="账户启用"
            on={f.enabled}
            set={(v) => edit("enabled", v)}
            hint="停用后退出登录并撤销节点使用权限。"
          />
          <Toggle
            label="客服权限"
            on={f.role === "support"}
            set={(v) => edit("role", v ? "support" : "user")}
            hint="查看用户套餐与订单，处理普通工单；不开放账户修改、资金操作和系统配置。"
          />
          <Toggle
            label="管理员权限"
            on={f.role === "admin"}
            set={(v) => edit("role", v ? "admin" : "user")}
            hint="管理员可管理全站账户、余额、服务器及安全配置。"
          />
          <div className="drawer-actions">
            <button
              type="button"
              className="secondary"
              disabled={busy}
              onClick={close}
            >
              取消
            </button>
            <button className="primary" disabled={busy}>
              {busy ? "保存中…" : "保存用户设置"}
            </button>
          </div>
        </form>
      )}
    </dialog>
  );
}
export function MembersPage() {
  const [planFilter, setPlanFilter] = useState("");
  const plans = useData<{ items: { id: number; name: string }[] }>(
    "/admin/plans",
  );
  const [size, S] = usePageSize("users");
  const [page, setPage] = useState(1),
    [q, setQ] = useState(""),
    [status, setStatus] = useState(""),
    [selected, select] = useState<number | null>(null),
    [action, setAction] = useState<{ type: string; user: Row } | null>(null),
    [notice, setNotice] = useState(""),
    [create, setCreate] = useState(false),
    [form, setForm] = useState({ name: "", email: "", password: "" }),
    [error, err] = useState(""),
    [busy, b] = useState(false);
  const api = useContext(Context),
    data = useUserSearch<Row>(
      "admin",
      q,
      `?page=${page}&page_size=${size}&status=${status}${planFilter ? `&plan_id=${planFilter}` : ""}`,
      true,
    );
  return (
    <>
      <Heading title="用户管理">
        <button className="primary" onClick={() => setCreate(true)}>
          <Plus size={17} />
          创建用户
        </button>
      </Heading>
      <Message text={notice} good />
      <section className="card">
        <div className="business-toolbar">
          <Field label="搜索用户">
            <input
              placeholder="用户名、邮箱或订阅链接"
              maxLength={2048}
              autoComplete="off"
              spellCheck={false}
              value={q}
              onChange={(e) => {
                setQ(e.target.value);
                setPage(1);
              }}
            />
          </Field>
          <Field label="账户状态">
            <select
              value={status}
              onChange={(e) => {
                setStatus(e.target.value);
                setPage(1);
              }}
            >
              <option value="">全部状态</option>
              <option value="active">已启用</option>
              <option value="disabled">已停用</option>
            </select>
          </Field>
          <Field label="按套餐筛选用户">
            <select
              value={planFilter}
              onChange={(e) => {
                setPlanFilter(e.target.value);
                setPage(1);
              }}
            >
              <option value="">全部套餐</option>
              <option value="0">无有效套餐</option>
              {plans.data?.items.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </Field>
        </div>
        <Message text={data.error} />
        <div className="table-scroll">
          <table>
            <thead>
              <tr>
                <th>用户</th>
                <th>套餐计划</th>
                <th>到期时间</th>
                <th>已用 / 总流量</th>
                <th>在线设备</th>
                <th>余额</th>
                <th>账户状态</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {data.data?.items.map((u: Row) => (
                <tr key={u.id}>
                  <td>
                    <div className="cell-lines">
                      <b>{u.name}</b>
                      <small>{u.email}</small>
                      {u.role === "admin" && (
                        <span className="badge blue">管理员</span>
                      )}
                      {u.role === "support" && (
                        <span className="badge blue">客服</span>
                      )}
                    </div>
                  </td>
                  <td>{u.grant?.plan_name || "无套餐"}</td>
                  <td>
                    {u.grant?.one_time
                      ? "无到期时间"
                      : u.grant?.expires_at
                        ? stamp(u.grant.expires_at)
                        : "无有效套餐"}
                  </td>
                  <td>
                    {u.grant
                      ? bytes(u.grant.upload + u.grant.download) +
                        " / " +
                        (u.grant.metered_rate ? "按流量计费" : bytes(u.grant.quota_bytes))
                      : "—"}
                  </td>
                  <td>{u.online_devices}</td>
                  <td>{money(u.available_balance_cents ?? u.balance_cents)}</td>
                  <td>
                    <span className={"badge " + (u.enabled ? "green" : "red")}>
                      {u.enabled ? "已启用" : "已停用"}
                    </span>
                  </td>
                  <td>
                    <UserMenu
                      user={u}
                      onAction={(type) =>
                        type === "settings"
                          ? select(u.id)
                          : setAction({ type, user: u })
                      }
                    />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <Pager
          data={data.data}
          change={setPage}
          size={size}
          onSize={(n) => {
            S(n);
            setPage(1);
          }}
        />
      </section>
      {action && (
        <UserActionDialog
          type={action.type}
          user={action.user}
          close={() => setAction(null)}
          done={() => {
            setNotice(
              action.type === "rotate"
                ? "订阅与节点密码已重置，旧链接已失效。"
                : action.type === "reset"
                  ? "流量已重置，节点同步后生效。"
                  : action.type === "delete"
                    ? "用户已删除，历史订单与账务已保留。"
                    : "操作已完成。",
            );
            setAction(null);
            data.refresh();
          }}
        />
      )}
      {selected !== null && (
        <UserDrawer
          id={selected}
          close={() => select(null)}
          done={() => {
            select(null);
            data.refresh();
          }}
        />
      )}
      {create && (
        <Modal title="创建用户" close={() => setCreate(false)}>
          <form
            className="stack-form"
            onSubmit={async (e) => {
              e.preventDefault();
              b(true);
              err("");
              try {
                await api("/admin/users", "POST", form);
                setCreate(false);
                setForm({ name: "", email: "", password: "" });
                data.refresh();
              } catch (e) {
                err((e as Error).message);
              } finally {
                b(false);
              }
            }}
          >
            <Message text={error} />
            {[
              ["name", "昵称", "text"],
              ["email", "邮箱地址", "email"],
              ["password", "密码", "password"],
            ].map(([k, label, type]) => (
              <Field key={k} label={label}>
                <input
                  required
                  type={type}
                  minLength={
                    k === "password" ? 12 : k === "name" ? 2 : undefined
                  }
                  value={form[k as keyof typeof form]}
                  onChange={(e) => setForm({ ...form, [k]: e.target.value })}
                />
              </Field>
            ))}
            <Actions
              busy={busy}
              close={() => setCreate(false)}
              label="创建用户"
            />
          </form>
        </Modal>
      )}
    </>
  );
}
const orderTypes: Record<string, string> = {
    new: "新购",
    renew: "续费",
    change: "更换套餐",
    reset: "重置流量",
    topup: "余额充值",
  },
  orderStatus: Record<string, string> = {
    pending: "待支付",
    paid: "已支付",
    cancelled: "已取消",
  },
  commissionStatus: Record<string, string> = {
    none: "无佣金",
    pending: "待结算",
    credited: "已入余额",
    cancelled: "已取消",
  };
export function OrdersPage({ admin = false }: { admin?: boolean }) {
  const [size, S] = usePageSize("orders");
  const params = new URLSearchParams(location.search),
    userId = admin ? params.get("user_id") : null;
  const api = useContext(Context),
    [page, setPage] = useState(1),
    [q, setQ] = useState(""),
    [status, setStatus] = useState(
      admin && params.get("status") === "review" ? "review" : "",
    ),
    data = useData<Row>(
      `${admin ? "/admin" : ""}/orders?page=${page}&page_size=${size}&q=${encodeURIComponent(q)}&status=${status}${userId ? `&user_id=${encodeURIComponent(userId)}` : ""}`,
      true,
    ),
    [error, err] = useState(""),
    [busy, setBusy] = useState<number | null>(null);
  const [manual, setManual] = useState<Row | null>(null);
  const [refund, setRefund] = useState<Row | null>(null);
  const [reference, setReference] = useState("");
  return (
    <>
      <Heading
        title={admin ? (userId ? "TA的订单" : "订单管理") : "我的订单"}
        sub={
          userId ? `用户 #${userId} · ${params.get("email") || ""}` : undefined
        }
      />
      {userId && (
        <p>
          <a href="/admin/users">返回用户管理</a> ·{" "}
          <a href="/admin/orders">查看全部订单</a>
        </p>
      )}
      <Message text={error || data.error} />
      <section className="card">
        <div className="business-toolbar">
          <Field label="搜索订单">
            <input
              placeholder="订单号、邮箱或套餐"
              value={q}
              onChange={(e) => {
                setQ(e.target.value);
                setPage(1);
              }}
            />
          </Field>
          <Field label="订单状态">
            <select
              value={status}
              onChange={(e) => {
                setStatus(e.target.value);
                setPage(1);
              }}
            >
              <option value="">全部状态</option>
              {admin && <option value="review">异常收款待退款</option>}
              {Object.entries(orderStatus).map(([k, v]) => (
                <option key={k} value={k}>
                  {v}
                </option>
              ))}
            </select>
          </Field>
        </div>
        <div className="table-scroll">
          <table>
            <thead>
              <tr>
                <th>订单号</th>
                {admin && <th>用户</th>}
                <th>类型</th>
                <th>套餐计划</th>
                <th>周期</th>
                <th>支付金额</th>
                <th>订单状态</th>
                <th>佣金金额</th>
                <th>佣金状态</th>
                <th>创建时间</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {data.data?.items.map((o: Row) => (
                <tr key={o.id}>
                  <td className="mono">{o.number}</td>
                  {admin && <td>{o.email}</td>}
                  <td>{o.auto_renew ? "自动续费" : orderTypes[o.kind]}</td>
                  <td>{o.plan_name}</td>
                  <td>{cycles[o.cycle]}</td>
                  <td>
                    {money(o.amount_cents + (o.fee_cents || 0))}
                    {o.fee_cents > 0 && (
                      <small>含手续费 {money(o.fee_cents)}</small>
                    )}
                  </td>
                  <td>
                    <span
                      className={
                        "badge " + (o.status === "paid" ? "green" : "neutral")
                      }
                    >
                      {orderStatus[o.status]}
                    </span>
                    {o.cancel_reason && (
                      <small className="order-cancel-reason">
                        {o.cancel_reason}
                      </small>
                    )}
                    {o.payment_status === "review" && (
                      <small className="badge red">异常收款待退款</small>
                    )}
                    {o.payment_status === "refunded" && (
                      <small>
                        已确认外部退款：{o.payment_review?.reference}
                      </small>
                    )}
                    {o.payment_status === "credited" && (
                      <small>到账款项已转入余额</small>
                    )}
                  </td>
                  <td>{money(o.commission_cents)}</td>
                  <td>{commissionStatus[o.commission_status]}</td>
                  <td>{stamp(o.created_at)}</td>
                  {admin ? (
                    <td>
                      {o.payment_status === "review" && (
                        <button
                          className="text-button"
                          onClick={() => {
                            setRefund(o);
                            setReference("");
                            err("");
                          }}
                        >
                          处理退款
                        </button>
                      )}
                      {o.status === "pending" && (
                        <button
                          className="text-button"
                          onClick={() => setManual(o)}
                        >
                          人工处理
                        </button>
                      )}
                    </td>
                  ) : (
                    <td>
                      {o.status === "pending" && (
                        <div className="row-actions">
                          {[
                            ["pay", "去支付"],
                            ["cancel", "取消"],
                          ].map(([action, label]) => (
                            <button
                              key={action}
                              className="text-button"
                              disabled={busy !== null}
                              onClick={async () => {
                                setBusy(o.id);
                                err("");
                                try {
                                  if (action === "pay") {
                                    history.pushState(
                                      {},
                                      "",
                                      "/app/checkout?id=" + o.id,
                                    );
                                    window.dispatchEvent(
                                      new PopStateEvent("popstate"),
                                    );
                                    return;
                                  }
                                  await api(
                                    "/orders/" + o.id + "/" + action,
                                    "POST",
                                    {},
                                  );
                                  data.refresh();
                                } catch (e) {
                                  err((e as Error).message);
                                } finally {
                                  setBusy(null);
                                }
                              }}
                            >
                              {label}
                            </button>
                          ))}
                        </div>
                      )}
                    </td>
                  )}
                </tr>
              ))}
            </tbody>
          </table>
          {data.data && !data.data.items.length && (
            <div className="empty">
              <ShoppingBag />
              <p>暂无订单</p>
            </div>
          )}
        </div>
        <Pager
          data={data.data}
          change={setPage}
          size={size}
          onSize={(n) => {
            S(n);
            setPage(1);
          }}
        />
      </section>
      {refund && (
        <Modal
          title="确认已完成外部退款"
          close={() => {
            if (busy === null) setRefund(null);
          }}
        >
          <p>{refund.payment_review?.reason}</p>
          <p>
            实际到账：{money(refund.payment_review?.amount_cents || 0)} ·
            商户流水：{refund.payment_review?.trade_no}
          </p>
          <p>
            请先在支付商完成退款。此操作仅记录退款凭证，不会自动向支付商发起退款。
          </p>
          <Field label="退款凭证 / 商户退款流水号">
            <input
              value={reference}
              maxLength={200}
              onChange={(e) => setReference(e.target.value)}
            />
          </Field>
          <Message text={error} />
          <button
            className="primary"
            disabled={busy !== null || reference.trim().length < 3}
            onClick={async () => {
              setBusy(refund.id);
              err("");
              try {
                await api(`/admin/orders/${refund.id}/refund-confirm`, "POST", {
                  reference,
                });
                setRefund(null);
                data.refresh();
              } catch (e) {
                err((e as Error).message);
              } finally {
                setBusy(null);
              }
            }}
          >
            确认已退款并记录
          </button>
        </Modal>
      )}
      {manual && (
        <ManualOrder
          order={manual}
          close={() => setManual(null)}
          done={() => {
            setManual(null);
            data.refresh();
          }}
        />
      )}
    </>
  );
}
export { StorePage } from "../business";
export function InvitationsPage() {
  const api = useContext(Context),
    data = useData<Row>("/invitations"),
    [count, set] = useState(1),
    [error, err] = useState(""),
    [message, msg] = useState(""),
    [busy, b] = useState(false);
  return (
    <>
      <Heading
        title="我的邀请"
        sub="邀请码仅可使用一次，返现于订单支付成功后结算。"
      />
      <Message text={error || data.error} />
      <Message text={message} good />
      <div className="business-metrics">
        <section className="card">
          <Gift />
          <span>已邀请用户</span>
          <strong>{data.data?.invited || 0}</strong>
        </section>
        <section className="card">
          <Wallet />
          <span>累计返现</span>
          <strong>{money(data.data?.earned_cents || 0)}</strong>
        </section>
        <section className="card">
          <span>购买套餐返现比例</span>
          <strong>{(data.data?.commission_bps || 0) / 100}%</strong>
          <small>
            {data.data?.commission_first_only
              ? "仅被邀请人的首次付费套餐订单返利"
              : "付费套餐购买与续费均可返利"}
            ；充值与流量重置不参与。
          </small>
        </section>
      </div>
      <section className="card">
        <div className="business-toolbar">
          <Field label="生成数量">
            <input
              type="number"
              min={1}
              max={100}
              value={count}
              onChange={(e) => set(+e.target.value)}
            />
          </Field>
          <button
            className="primary"
            disabled={busy}
            onClick={async () => {
              b(true);
              err("");
              try {
                await api("/invitations", "POST", { count });
                data.refresh();
              } catch (e) {
                err((e as Error).message);
              } finally {
                b(false);
              }
            }}
          >
            生成邀请码
          </button>
          <small>最多保留 {data.data?.code_limit || 0} 个未使用邀请码</small>
        </div>
        <div className="table-scroll">
          <table>
            <thead>
              <tr>
                <th>邀请码</th>
                <th>状态</th>
                <th>创建时间</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {data.data?.codes.map((v: Row) => (
                <tr key={v.code}>
                  <td className="mono">{v.code}</td>
                  <td>
                    <span className={"badge " + (v.used ? "neutral" : "green")}>
                      {v.used ? "已使用" : "可使用"}
                    </span>
                  </td>
                  <td>{stamp(v.created_at)}</td>
                  <td>
                    {!v.used && (
                      <button
                        className="text-button"
                        onClick={async () => {
                          try {
                            await navigator.clipboard.writeText(
                              location.origin + "/register?invite=" + v.code,
                            );
                            msg("邀请链接已复制");
                          } catch {
                            err("复制失败，请选择邀请码复制");
                          }
                        }}
                      >
                        <Copy size={14} />
                        复制邀请链接
                      </button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
    </>
  );
}
export function SettingsTabs({ basic }: { basic: React.ReactNode }) {
  const [tab, set] = useState("general");
  return (
    <>
      <div className="settings-tabs" role="tablist">
        {[
          ["general", "站点信息"],
          ["domains", "绑定域名"],
          ["registration", "注册要求"],
          ["captcha", "人机验证"],
          ["invitation", "邀请返现"],
          ["mail", "邮件服务"],
          ["telegram", "Telegram"],
          ["templates", "邮件模板"],
          ["subscription", "订阅设置"],
          ["private-doh", "私有 DoH"],
          ["clients", "订阅模板"],
        ].map(([k, v]) => (
          <button
            key={k}
            role="tab"
            aria-selected={tab === k}
            className={tab === k ? "active" : ""}
            onClick={() => set(k)}
          >
            {v}
          </button>
        ))}
      </div>
      {tab === "general" ? (
        basic
      ) : tab === "domains" ? (
        <DomainSettings />
      ) : tab === "telegram" ? (
        <TelegramSettings />
      ) : tab === "templates" ? (
        <MailTemplates />
      ) : tab === "subscription" ? (
        <OperationsSettings />
      ) : tab === "private-doh" ? (
        <BuiltinDohSettings />
      ) : tab === "clients" ? (
        <SubscriptionTemplates />
      ) : (
        <SecuritySettings key={tab} section={tab} />
      )}
    </>
  );
}
function SecuritySettings({ section }: { section: string }) {
  const api = useContext(Context),
    data = useData<Row>("/admin/security-settings"),
    [f, set] = useState<Row | null>(null),
    [error, err] = useState(""),
    [message, msg] = useState(""),
    [busy, b] = useState(false),
    [recipient, recipientSet] = useState(""),
    [domains, dom] = useState("");
  useEffect(() => {
    if (data.data) {
      set(data.data.config);
      dom(data.data.config.email_whitelist.join("\n"));
    }
  }, [data.data]);
  const edit = (k: string, v: any) => set(f ? { ...f, [k]: v } : null);
  const provider = f?.captcha_provider ?? "turnstile";
  const google = provider !== "turnstile";
  return (
    <>
      <Heading
        title={
          {
            registration: "注册要求",
            captcha: "人机验证",
            invitation: "邀请返现",
            mail: "邮件服务",
          }[section] || "站点设置"
        }
        sub="留空的密钥字段保留现有密钥。"
      />
      <section className="card settings-business">
        <Message text={error || data.error} />
        <Message text={message} good />
        {f && (
          <form
            className="stack-form"
            onSubmit={async (e) => {
              e.preventDefault();
              b(true);
              err("");
              msg("");
              try {
                await api("/admin/security-settings", "PUT", {
                  version: data.data?.version,
                  config: {
                    ...f,
                    email_whitelist: domains
                      .split(/[\n,，]/)
                      .map((v) => v.trim())
                      .filter(Boolean),
                  },
                });
                msg("配置已保存");
                window.dispatchEvent(new Event("site-settings-changed"));
                data.refresh();
              } catch (e) {
                err((e as Error).message);
              } finally {
                b(false);
              }
            }}
          >
            {section === "registration" && (
              <>
                <Toggle
                  label="禁止多别名邮箱注册"
                  on={!!f.disallow_alias}
                  set={(v) => edit("disallow_alias", v)}
                />
                <p className="muted">
                  禁止 + 别名；Gmail 需使用不含点号的 gmail.com
                  主地址。其他服务商无法统一识别的别名仍需配合邀请规则。
                </p>
                <Toggle
                  label="注册必须验证邮箱"
                  on={f.email_verification}
                  set={(v) => edit("email_verification", v)}
                  hint="启用后，用户必须提交 10 分钟内有效的邮箱验证码。"
                />
                <Toggle
                  label="强制邀请注册"
                  on={f.invite_required}
                  set={(v) => edit("invite_required", v)}
                  hint="启用后注册必须填写有效邀请码。"
                />
                <Toggle
                  label="邀请码可循环使用"
                  on={!!f.invite_reusable}
                  set={(v) => edit("invite_reusable", v)}
                  hint="开启后已有邀请码也可重复使用；关闭后，已使用的邀请码不可再次注册。"
                />
                <Field
                  label="邮箱后缀白名单"
                  hint="每行一个域名，例如 gmail.com。留空不限制；精确匹配，不包含子域名。"
                >
                  <textarea
                    rows={5}
                    value={domains}
                    onChange={(e) => dom(e.target.value)}
                  />
                </Field>
              </>
            )}
            {section === "captcha" && (
              <>
                <Toggle
                  label="启用图形验证码"
                  on={!!f.image_captcha_enabled}
                  set={(v) => edit("image_captcha_enabled", v)}
                  hint="用于登录、注册和找回密码；可与第三方人机验证同时启用。"
                />
                <Toggle
                  label="启用第三方人机验证"
                  on={!!f.turnstile_enabled}
                  set={(v) =>
                    set({
                      ...f,
                      turnstile_enabled: v,
                      ...(v && !f.turnstile_login && !f.turnstile_register
                        ? { turnstile_login: true, turnstile_register: true }
                        : {}),
                    })
                  }
                  hint="关闭后保留密钥与验证场景，不影响图形验证码。"
                />
                {f.turnstile_enabled && (
                  <>
                    <Field label="验证服务与类型">
                      <select
                        value={provider}
                        onChange={(e) =>
                          edit("captcha_provider", e.target.value)
                        }
                      >
                        <option value="turnstile">Cloudflare Turnstile</option>
                        <option value="recaptcha_v2">
                          Google reCAPTCHA v2（复选框）
                        </option>
                        <option value="recaptcha_v3">
                          Google reCAPTCHA v3（评分）
                        </option>
                      </select>
                    </Field>
                    {google ? (
                      <>
                        <Field
                          label="reCAPTCHA Site Key"
                          hint="请为所选版本配置配对的密钥，并在 Google 控制台授权实际使用的站点域名。"
                        >
                          <input
                            value={f[provider]?.site_key || ""}
                            onChange={(e) =>
                              edit(provider, {
                                ...f[provider],
                                site_key: e.target.value,
                              })
                            }
                          />
                        </Field>
                        <Field
                          label="reCAPTCHA Secret Key"
                          hint={
                            data.data?.["has_" + provider + "_secret"]
                              ? "已配置，留空保留"
                              : "尚未配置"
                          }
                        >
                          <input
                            type="password"
                            autoComplete="new-password"
                            value={f[provider]?.secret || ""}
                            onChange={(e) =>
                              edit(provider, {
                                ...f[provider],
                                secret: e.target.value,
                              })
                            }
                          />
                        </Field>
                        {provider === "recaptcha_v3" && (
                          <Field
                            label="最低通过评分"
                            hint="低于此评分将拒绝请求。默认 0.5。"
                          >
                            <input
                              type="number"
                              min="0"
                              max="1"
                              step="any"
                              required
                              value={f.recaptcha_min_score ?? 0.5}
                              onChange={(e) =>
                                edit(
                                  "recaptcha_min_score",
                                  e.target.value === ""
                                    ? ""
                                    : e.target.valueAsNumber,
                                )
                              }
                            />
                          </Field>
                        )}
                      </>
                    ) : (
                      <>
                        <Field
                          label="Turnstile Site Key"
                          hint={
                            "请在 Cloudflare 组件中授权 " +
                            location.hostname +
                            "，并使用同一组件的 Site Key 与 Secret Key。"
                          }
                        >
                          <input
                            value={f.turnstile_site_key}
                            onChange={(e) =>
                              edit("turnstile_site_key", e.target.value)
                            }
                          />
                        </Field>
                        <Field
                          label="Turnstile Secret Key"
                          hint={
                            data.data?.has_turnstile_secret
                              ? "已配置，留空保留"
                              : "尚未配置"
                          }
                        >
                          <input
                            type="password"
                            autoComplete="new-password"
                            value={f.turnstile_secret}
                            onChange={(e) =>
                              edit("turnstile_secret", e.target.value)
                            }
                          />
                        </Field>
                      </>
                    )}
                    <Toggle
                      label="注册人机验证"
                      on={f.turnstile_register}
                      set={(v) => edit("turnstile_register", v)}
                    />
                    <Toggle
                      label="登录人机验证"
                      on={f.turnstile_login}
                      set={(v) => edit("turnstile_login", v)}
                    />
                    <p className="muted">
                      请在验证服务中允许当前站点域名。Secret Key 仅存于服务器。
                    </p>
                  </>
                )}
              </>
            )}
            {section === "invitation" && (
              <>
                <Toggle
                  label="允许余额提现"
                  on={!!f.withdrawal_enabled}
                  set={(v) => edit("withdrawal_enabled", v)}
                />
                <fieldset className="plan-bindings">
                  <legend>提现方式</legend>
                  {[
                    ["alipay", "支付宝"],
                    ["usdt", "USDT"],
                  ].map(([id, label]) => (
                    <label key={id}>
                      <input
                        type="checkbox"
                        checked={(f.withdrawal_methods || []).includes(id)}
                        onChange={(e) =>
                          edit(
                            "withdrawal_methods",
                            e.target.checked
                              ? [...(f.withdrawal_methods || []), id]
                              : (f.withdrawal_methods || []).filter(
                                  (m: string) => m !== id,
                                ),
                          )
                        }
                      />
                      {label}
                    </label>
                  ))}
                </fieldset>

                <Field label="每用户可保留的邀请码数量">
                  <input
                    type="number"
                    required
                    min="0"
                    max="100"
                    value={f.invite_code_limit}
                    onChange={(e) => edit("invite_code_limit", +e.target.value)}
                  />
                </Field>
                <Toggle
                  label="仅首次返利"
                  on={f.commission_first_only}
                  set={(v) => edit("commission_first_only", v)}
                  hint="开启后仅被邀请人的首笔成功付费套餐订单返利；取消、充值和流量重置不计入。规则对新订单生效。"
                />
                <Field
                  label="邀请购买返现比例（%）"
                  hint="按实际支付金额计算，保留到分。直接邀请人获得余额返现，未支付订单与流量重置不参与。"
                >
                  <input
                    type="number"
                    min="0"
                    max="100"
                    step="0.01"
                    required
                    value={f.commission_bps / 100}
                    onChange={(e) =>
                      edit("commission_bps", Math.round(+e.target.value * 100))
                    }
                  />
                </Field>
              </>
            )}
            {section === "mail" && (
              <>
                <div className="form-columns">
                  <Field label="SMTP 主机">
                    <input
                      value={f.smtp_host}
                      onChange={(e) => edit("smtp_host", e.target.value)}
                    />
                  </Field>
                  <Field label="SMTP 端口">
                    <input
                      type="number"
                      min="1"
                      max="65535"
                      value={f.smtp_port}
                      onChange={(e) => edit("smtp_port", +e.target.value)}
                    />
                  </Field>
                </div>
                <Field label="加密方式">
                  <select
                    value={f.smtp_security}
                    onChange={(e) => edit("smtp_security", e.target.value)}
                  >
                    <option value="tls">TLS（通常为 465）</option>
                    <option value="starttls">STARTTLS（通常为 587）</option>
                  </select>
                </Field>
                <Field label="SMTP 用户名">
                  <input
                    value={f.smtp_username}
                    onChange={(e) => edit("smtp_username", e.target.value)}
                  />
                </Field>
                <Field
                  label="SMTP 密码"
                  hint={
                    data.data?.has_smtp_password
                      ? "已配置，留空保留"
                      : "尚未配置"
                  }
                >
                  <input
                    type="password"
                    autoComplete="new-password"
                    value={f.smtp_password}
                    onChange={(e) => edit("smtp_password", e.target.value)}
                  />
                </Field>
                <Field label="发件人邮箱">
                  <input
                    type="email"
                    value={f.smtp_from}
                    onChange={(e) => edit("smtp_from", e.target.value)}
                  />
                </Field>
                <Field label="测试邮件收件人">
                  <input
                    type="email"
                    value={recipient}
                    onChange={(e) => recipientSet(e.target.value)}
                    placeholder="填写真实的收件邮箱"
                  />
                </Field>
                <button
                  type="button"
                  className="secondary"
                  disabled={busy || !recipient}
                  onClick={async () => {
                    b(true);
                    err("");
                    try {
                      await api("/admin/smtp-test", "POST", { recipient });
                      msg(
                        "SMTP 已接受测试邮件，请检查收件箱与垃圾邮件。使用已保存的 SMTP 设置。",
                      );
                    } catch (e) {
                      err((e as Error).message);
                    } finally {
                      b(false);
                    }
                  }}
                >
                  <Mail size={16} />
                  发送真实测试邮件
                </button>
              </>
            )}
            <button className="primary" disabled={busy}>
              {busy ? "保存中…" : "保存配置"}
            </button>
          </form>
        )}
      </section>
    </>
  );
}
