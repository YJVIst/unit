import { storePrices } from "../plan-prices";
import {
  Activity,
  Copy,
  Gift,
  KeyRound,
  MoreHorizontal,
  Plus,
  RefreshCw,
  Settings,
  ShoppingBag,
  Trash2,
} from "lucide-react";
import { useContext, useEffect, useRef, useState } from "react";
import {
  Context,
  Field,
  Message,
  Modal,
  bytes,
  stamp,
  useData,
} from "../network";
import { TrafficPage } from "./operations";
type Row = Record<string, any>;
const actions = [
  ["settings", "用户设置", Settings],
  ["assign", "分配订单", Plus],
  ["copy", "复制该用户订阅 URL", Copy],
  ["copy-doh", "复制该用户 DoH 链接", Copy],
  ["rotate", "重置订阅与节点密码", KeyRound],
  ["orders", "TA的订单", ShoppingBag],
  ["invitations", "TA的邀请", Gift],
  ["traffic", "TA的流量记录", Activity],
  ["reset", "重置流量", RefreshCw],
  ["delete", "删除该用户", Trash2],
] as const;
const cycles: Record<string, string> = {
  monthly: "月付",
  quarterly: "季付",
  half_yearly: "半年付",
  yearly: "年付",
  one_time: "一次性",
  reset: "重置流量",
};
const money = (n: number) => "¥" + (n / 100).toFixed(2);
function orders(user: Row) {
  history.pushState(
    {},
    "",
    `/admin/orders?user_id=${user.id}&email=${encodeURIComponent(user.email)}`,
  );
  window.dispatchEvent(new PopStateEvent("popstate"));
}
export function UserMenu({
  user,
  onAction,
}: {
  user: Row;
  onAction: (type: string) => void;
}) {
  const ref = useRef<HTMLDivElement>(null),
    trigger = useRef<HTMLButtonElement>(null),
    [open, O] = useState(false),
    id = `user-menu-${user.id}`;
  return (
    <>
      <button
        ref={trigger}
        className="icon-btn"
        aria-label={`用户操作：${user.email}`}
        aria-haspopup="menu"
        aria-expanded={open}
        popoverTarget={id}
        onClick={() => {
          const r = trigger.current!.getBoundingClientRect(),
            el = ref.current!;
          el.style.left =
            Math.max(8, Math.min(r.right - 242, innerWidth - 250)) + "px";
          el.style.top =
            Math.max(8, Math.min(r.bottom + 6, innerHeight - 410)) + "px";
        }}
      >
        <MoreHorizontal size={20} />
      </button>
      <div
        ref={ref}
        id={id}
        popover="auto"
        role="menu"
        aria-label={`操作 ${user.email}`}
        className="user-action-menu"
        onToggle={(e) => {
          const next = e.currentTarget.matches(":popover-open");
          O(next);
          if (next)
            ref.current?.querySelector<HTMLButtonElement>("button")?.focus();
        }}
        onKeyDown={(e) => {
          const buttons = Array.from(ref.current!.querySelectorAll("button")),
            i = buttons.indexOf(document.activeElement as HTMLButtonElement);
          if (["ArrowDown", "ArrowUp", "Home", "End"].includes(e.key)) {
            e.preventDefault();
            buttons[
              e.key === "Home"
                ? 0
                : e.key === "End"
                  ? buttons.length - 1
                  : (i + (e.key === "ArrowDown" ? 1 : -1) + buttons.length) %
                    buttons.length
            ]?.focus();
          }
        }}
      >
        {actions
          .filter(([type]) => type !== "reset" || !user.grant?.metered_rate)
          .map(([type, label, Icon]) => (
            <button
              role="menuitem"
              className={type === "delete" ? "danger-text" : ""}
              key={type}
              onClick={() => {
                ref.current?.hidePopover();
                trigger.current?.focus();
                if (type === "orders") orders(user);
                else onAction(type);
              }}
            >
              <Icon size={16} />
              {label}
            </button>
          ))}
      </div>
    </>
  );
}
function InviteList({ id }: { id: number }) {
  const [page, P] = useState(1),
    data = useData<Row>(`/admin/users/${id}/invitations?page=${page}`);
  return (
    <>
      <Message text={data.error} />
      <div className="table-scroll">
        <table>
          <thead>
            <tr>
              <th>被邀请用户</th>
              <th>注册时间</th>
              <th>套餐实付</th>
              <th>已返利</th>
            </tr>
          </thead>
          <tbody>
            {data.data?.items.map((u: Row) => (
              <tr key={u.id}>
                <td>
                  {u.email}
                  <small className="block">{u.name}</small>
                </td>
                <td>{stamp(u.created_at)}</td>
                <td>{money(u.paid_cents)}</td>
                <td>{money(u.commission_cents)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      {data.data && !data.data.items.length && (
        <p className="empty">暂无邀请记录。</p>
      )}
      <div className="pager">
        <span>
          共 {data.data?.total ?? 0} 位 · 第 {page} 页
        </span>
        <button
          className="secondary"
          disabled={page === 1}
          onClick={() => P(page - 1)}
        >
          上一页
        </button>
        <button
          className="secondary"
          disabled={!data.data || page * 20 >= data.data.total}
          onClick={() => P(page + 1)}
        >
          下一页
        </button>
      </div>
    </>
  );
}
function AssignOrder({ user, close }: { user: Row; close: () => void }) {
  const api = useContext(Context),
    plans = useData<Row>("/admin/plans"),
    [plan, P] = useState(""),
    [cycle, C] = useState(""),
    [coupon, CO] = useState(""),
    [quote, Q] = useState<Row | null>(null),
    [error, E] = useState(""),
    [busy, B] = useState(false),
    [key] = useState(() => crypto.randomUUID());
  const selected = plans.data?.items.find((p: Row) => p.id === Number(plan));
  const options = Object.entries(
    storePrices(selected?.prices || {}, Number(plan), user.grant, selected?.renewals_paused),
  );
  useEffect(() => {
    let active = true;
    Q(null);
    E("");
    if (plan && cycle) {
      api<Row>(`/admin/users/${user.id}/orders/quote`, "POST", {
        plan_id: Number(plan),
        cycle,
        coupon,
      })
        .then((v) => {
          if (active) Q(v);
        })
        .catch((e) => {
          if (active) E(e.message);
        });
    }
    return () => {
      active = false;
    };
  }, [api, user.id, plan, cycle, coupon]);
  return (
    <form
      className="stack-form"
      onSubmit={async (e) => {
        e.preventDefault();
        if (!quote) return;
        B(true);
        E("");
        try {
          const latest = await api<Row>(
            `/admin/users/${user.id}/orders/quote`,
            "POST",
            { plan_id: Number(plan), cycle, coupon },
          );
          if (
            latest.amount_cents !== quote.amount_cents ||
            latest.credit_cents !== quote.credit_cents ||
            latest.user_version !== quote.user_version ||
            latest.kind !== quote.kind
          ) {
            Q(latest);
            E("用户资料或折抵金额已变化，请核对更新后的金额后重新确认。");
            return;
          }
          await api(`/admin/users/${user.id}/orders`, "POST", {
            plan_id: Number(plan),
            cycle,
            coupon,
            idempotency: key,
            expected_amount_cents: quote.amount_cents,
            user_version: quote.user_version,
          });
          orders(user);
        } catch (e) {
          E((e as Error).message);
          try {
            Q(
              await api<Row>(`/admin/users/${user.id}/orders/quote`, "POST", {
                plan_id: Number(plan),
                cycle,
                coupon,
              }),
            );
          } catch {
            Q(null);
          }
        } finally {
          B(false);
        }
      }}
    >
      <p>
        创建待支付订单后，用户可自行支付；如已线下收款，可在该订单的“人工处理”中填写凭证并开通。
      </p>
      <Message text={error || plans.error} />
      <Field label="分配套餐">
        <select
          required
          value={plan}
          onChange={(e) => {
            P(e.target.value);
            C("");
            Q(null);
          }}
        >
          <option value="">请选择套餐</option>
          {plans.data?.items
            .filter(
              (p: Row) =>
                p.enabled && !p.metered_rate && (p.listed || p.id === user.grant?.plan_id),
            )
            .map((p: Row) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
        </select>
      </Field>
      <Field label="订单周期">
        <select
          required
          value={cycle}
          onChange={(e) => {
            C(e.target.value);
            Q(null);
          }}
        >
          <option value="">请选择周期</option>
          {options.map(([k, v]) => (
            <option key={k} value={k}>
              {cycles[k] || k} · {money(Number(v))}
            </option>
          ))}
        </select>
      </Field>
      {plan && !options.length && (
        <Message text="该套餐未配置可购买周期，请先到套餐管理设置价格。" />
      )}
      <Field label="订单优惠券（可选）">
        <input
          value={coupon}
          maxLength={64}
          onChange={(e) => {
            CO(e.target.value);
            Q(null);
          }}
        />
      </Field>
      {quote && (
        <div className="info-inline">
          应付 {money(quote.amount_cents)} · 优惠 {money(quote.discount_cents)}{" "}
          · 原套餐折抵 {money(quote.credit_cents)}
        </div>
      )}
      <div className="row-actions">
        <button
          type="button"
          className="secondary"
          disabled={busy}
          onClick={close}
        >
          取消
        </button>
        <button className="primary" disabled={busy || !quote}>
          {busy ? "正在创建…" : "创建待支付订单"}
        </button>
      </div>
    </form>
  );
}
export function UserActionDialog({
  type,
  user,
  close,
  done,
}: {
  type: string;
  user: Row;
  close: () => void;
  done: () => void;
}) {
  const api = useContext(Context),
    data = useData<Row>(`/admin/users/${user.id}`),
    [error, E] = useState(""),
    [busy, B] = useState(false),
    [email, EM] = useState(""),
    [url, U] = useState(""),
    [message, M] = useState("");
  useEffect(() => {
    if (!["copy", "copy-doh"].includes(type)) return;
    let active = true;
    api<Row>(
      `/admin/users/${user.id}/${type === "copy-doh" ? "doh" : "subscription"}`,
    )
      .then(async (v) => {
        if (!active) return;
        U(v.url);
        try {
          await navigator.clipboard.writeText(v.url);
          if (active)
            M(type === "copy-doh" ? "DoH 链接已复制" : "订阅链接已复制");
        } catch {
          if (active) M("链接已读取，请点击复制或选中下方链接复制。");
        }
      })
      .catch((e) => {
        if (active) E(e.message);
      });
    return () => {
      active = false;
    };
  }, [api, type, user.id]);
  const title = actions.find((a) => a[0] === type)?.[1] || "用户操作";
  async function run() {
    if (!data.data) return;
    B(true);
    E("");
    try {
      const u = data.data;
      await api(
        type === "delete"
          ? `/admin/users/${user.id}`
          : `/admin/users/${user.id}/${type === "reset" ? "reset-traffic" : "rotate"}`,
        type === "delete" ? "DELETE" : "POST",
        { version: u.edit_version, email, grant_id: u.grant?.id ?? null },
      );
      done();
    } catch (e) {
      E((e as Error).message);
    } finally {
      B(false);
    }
  }
  return (
    <Modal
      title={title}
      close={() => {
        if (!busy) close();
      }}
    >
      <p className="action-user">
        {user.email} · 用户 #{user.id}
      </p>
      <Message text={error || data.error} />
      {!data.data && !data.error && <p>正在读取用户资料…</p>}
      {type === "assign" && data.data && (
        <AssignOrder user={data.data} close={close} />
      )}
      {["copy", "copy-doh"].includes(type) && (
        <>
          <Message text={message} good />
          {url && (
            <>
              <Field
                label={
                  type === "copy-doh" ? "该用户 DoH 链接" : "该用户订阅 URL"
                }
              >
                <input
                  readOnly
                  value={url}
                  onFocus={(e) => e.currentTarget.select()}
                />
              </Field>
              <button
                className="primary"
                onClick={async () => {
                  try {
                    await navigator.clipboard.writeText(url);
                    M(
                      type === "copy-doh" ? "DoH 链接已复制" : "订阅链接已复制",
                    );
                  } catch {
                    M("请选中输入框中的链接复制。");
                  }
                }}
              >
                {type === "copy-doh" ? "复制 DoH 链接" : "复制订阅 URL"}
              </button>
            </>
          )}
        </>
      )}
      {type === "invitations" && <InviteList id={user.id} />}
      {type === "traffic" && <TrafficPage userId={user.id} />}
      {["rotate", "reset", "delete"].includes(type) && (
        <form
          className="stack-form"
          onSubmit={(e) => {
            e.preventDefault();
            void run();
          }}
        >
          <p>
            {type === "rotate"
              ? "旧订阅链接、全部节点密码及私有 DoH 密钥将失效。用户需重新导入订阅，节点同步期间可能短暂断线。"
              : type === "reset"
                ? "清零当前套餐已用流量，保留到期时间、固定重置日和历史流量记录；节点同步后生效。"
                : "删除后撤销登录、订阅与节点权限，用户从列表移除；历史订单、账务和审计记录保留。请先处理余额、待支付订单和提现。"}
          </p>
          {type === "reset" && data.data && (
            <p>
              当前套餐：{data.data.grant?.plan_name || "无套餐"} · 已使用{" "}
              {bytes(
                (data.data.grant?.upload || 0) +
                  (data.data.grant?.download || 0),
              )}
            </p>
          )}
          {type === "delete" && (
            <Field label="输入用户邮箱确认删除">
              <input
                required
                type="email"
                value={email}
                onChange={(e) => EM(e.target.value)}
                autoComplete="off"
              />
            </Field>
          )}
          <div className="row-actions">
            <button
              type="button"
              className="secondary"
              disabled={busy}
              onClick={close}
            >
              取消
            </button>
            <button
              className={type === "delete" ? "danger-button" : "primary"}
              disabled={
                busy ||
                !data.data ||
                (type === "delete" && email !== data.data.email) ||
                (type === "reset" && !data.data?.grant)
              }
            >
              {busy
                ? "正在处理…"
                : type === "delete"
                  ? "确认删除用户"
                  : type === "reset"
                    ? "确认重置流量"
                    : "确认重置订阅与节点密码"}
            </button>
          </div>
        </form>
      )}
    </Modal>
  );
}
