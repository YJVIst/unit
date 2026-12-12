import { SubscriptionAccess } from "./subscription-access";
import {
  SubscriptionLogsPage,
  SubscriptionAlertsPage,
} from "./subscription-monitor";
import { Masonry } from "../masonry";
import { DohFirewallPage } from "./doh-firewall";
import {
  DohLogsPage,
  DohAlertsPage,
  DohTrend,
  useDohOverview,
} from "./doh-monitor";
import { DohRecordsPage } from "./doh-service";
import { DohProvidersPage, type DohSettings } from "./doh";
import {
  Activity,
  ArrowRight,
  Check,
  CheckCircle2,
  Clock,
  FileText,
  Gift,
  Globe,
  Layers,
  LayoutDashboard,
  Mail,
  Monitor,
  Network,
  Plus,
  RefreshCw,
  Search,
  Server,
  Settings,
  ShieldCheck,
  ShoppingBag,
  UserPlus,
  Users,
  Wallet,
} from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { bytes as formatTraffic, useUserSearch } from "../network";
import { usePageSize } from "../pagination";
import { Communications } from "./communications";
import { MaintenancePage } from "./maintenance";
import {
  AccessRulesPage,
  CouponsPage,
  DocumentsPage,
  EmailChange,
  IncomeOverview,
  OperationsSettings,
  PaymentsPage,
  TicketsPage,
} from "./operations";

import { MembersPage, OrdersPage, SettingsTabs } from "./business";
import { NodesPage, PlansPage, ServersPage } from "./network";

import { SecurityPage } from "../account";
import {
  Audit,
  Avatar,
  Badge,
  Dialog,
  Field,
  Loading,
  Metric,
  Notice,
  Page,
  PageHeading,
  Pager,
  PasswordInput,
  Public,
  SettingsData,
  Shell,
  Stats,
  User,
  api,
  date,
  navigate,
  useRemote,
} from "../app-shared";
const dohNav = [
  { path: "/admin/doh/providers", name: "DNS 供应商", icon: Globe },
  { path: "/admin/doh/records", name: "私有解析记录", icon: Globe },
  { path: "/admin/doh/logs", name: "访问日志", icon: FileText },
  { path: "/admin/doh/alerts", name: "异常告警", icon: ShieldCheck },
  { path: "/admin/doh/firewall", name: "DoH 防火墙", icon: ShieldCheck },
];
const adminNav = [
  { path: "/admin", name: "总览", icon: LayoutDashboard },
  { path: "/admin/servers", name: "服务器管理", icon: Server },
  { path: "/admin/nodes", name: "节点管理", icon: Network },
  { path: "/admin/plans", name: "套餐管理", icon: Layers },
  { path: "/admin/orders", name: "订单管理", icon: ShoppingBag },
  { path: "/admin/payments", name: "支付配置", icon: Wallet },
  { path: "/admin/coupons", name: "优惠券管理", icon: Gift },
  { path: "/admin/tickets", name: "工单管理", icon: Mail },
  { path: "/admin/documents", name: "使用文档", icon: FileText },
  { path: "/admin/access-rules", name: "审计管理", icon: ShieldCheck },
  { path: "/admin/users", name: "用户管理", icon: Users },
  { path: "/admin/subscription-logs", name: "订阅日志", icon: FileText },
  {
    path: "/admin/subscription-firewall",
    name: "订阅防火墙",
    icon: ShieldCheck,
  },
  { path: "/admin/subscription-alerts", name: "订阅告警", icon: ShieldCheck },
  { path: "/admin/audit", name: "操作记录", icon: FileText },
  { path: "/admin/settings", name: "站点设置", icon: Settings },
  { path: "/admin/update", name: "面板更新", icon: Settings },
  { path: "/admin/recovery", name: "数据恢复", icon: FileText },
  { path: "/admin/security", name: "账户安全", icon: ShieldCheck },
];
function UserTable({
  items,
  actions,
}: {
  items: User[];
  actions?: (u: User) => ReactNode;
}) {
  return (
    <div className="table-scroll">
      <table>
        <thead>
          <tr>
            <th>用户</th>
            <th>角色</th>
            <th>状态</th>
            <th>创建时间</th>
            {actions && <th className="right">操作</th>}
          </tr>
        </thead>
        <tbody>
          {items.map((u) => (
            <tr key={u.id}>
              <td>
                <div className="person">
                  <Avatar user={u} />
                  <div>
                    <b>{u.name}</b>
                    <small>{u.email}</small>
                  </div>
                </div>
              </td>
              <td>
                <Badge tone={u.role === "admin" ? "blue" : "neutral"}>
                  {u.role === "admin" ? "管理员" : "普通用户"}
                </Badge>
              </td>
              <td>
                <span className={"status-text " + (!u.enabled ? "off" : "")}>
                  <i />
                  {u.enabled ? "正常" : "已停用"}
                </span>
              </td>
              <td className="table-date">{date(u.created_at)}</td>
              {actions && <td className="right">{actions(u)}</td>}
            </tr>
          ))}
        </tbody>
      </table>
      {!items.length && (
        <div className="empty">
          <Users size={28} />
          <b>还没有匹配的用户</b>
          <p>尝试调整搜索条件，或创建第一个用户。</p>
        </div>
      )}
    </div>
  );
}
function Chart({ data }: { data: Stats["trend"] }) {
  const max = Math.max(4, ...data.map((v) => v.count));
  const points = data
    .map((d, i) => `${36 + i * 88},${150 - (d.count / max) * 112}`)
    .join(" ");
  return (
    <div className="chart">
      <svg
        viewBox="0 0 600 190"
        role="img"
        aria-label="近七天已支付订单收入趋势"
      >
        <defs>
          <linearGradient id="area" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="var(--accent)" stopOpacity=".22" />
            <stop offset="100%" stopColor="var(--accent)" stopOpacity="0" />
          </linearGradient>
        </defs>
        {[0, 1, 2, 3, 4].map((n) => (
          <g key={n}>
            <line
              x1="36"
              x2="564"
              y1={150 - n * 28}
              y2={150 - n * 28}
              stroke="var(--line)"
              strokeDasharray="4 5"
            />
            <text x="9" y={154 - n * 28} fill="var(--text)" fontSize="10">
              {((max * n) / 400).toFixed(0)}
            </text>
          </g>
        ))}
        <polygon points={`36,150 ${points} 564,150`} fill="none" />
        <polyline
          points={points}
          fill="none"
          stroke="var(--accent)"
          strokeWidth="2.5"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
        {data.map((d, i) => (
          <g key={d.day}>
            <circle
              cx={36 + i * 88}
              cy={150 - (d.count / max) * 112}
              r="4"
              stroke="var(--surface)"
              strokeWidth="2"
              fill="var(--accent)"
            >
              <title>
                {d.day}：¥{(d.count / 100).toFixed(2)}
              </title>
            </circle>
            <text
              x={36 + i * 88}
              y="178"
              textAnchor="middle"
              fill="var(--text)"
              fontSize="11"
            >
              {d.day.slice(5).replace("-", "/")}
            </text>
          </g>
        ))}
      </svg>
    </div>
  );
}
function Overview({ user, dohEnabled }: { user: User; dohEnabled: boolean }) {
  const { data: d, error, loading, refresh } = useRemote<Stats>("/admin/stats");
  const [dohRevision, updateDoh] = useState(0);
  const doh = useDohOverview(dohEnabled, dohRevision);
  const income = useRemote<{ income: Record<string, number> }>(
    "/admin/overview",
  );
  return (
    <>
      <PageHeading title={`你好，${user.name}`}>
        <span className="date-chip">
          <Clock size={15} />
          {new Intl.DateTimeFormat("zh-CN", {
            month: "long",
            day: "numeric",
            weekday: "long",
          }).format(new Date())}
        </span>
        <button
          className="icon-btn bordered"
          aria-label="刷新总览"
          disabled={loading}
          onClick={() => {
            refresh();
            income.refresh();
            updateDoh((v) => v + 1);
          }}
        >
          <RefreshCw size={17} />
        </button>
      </PageHeading>
      <Notice text={error || doh.error} />
      {!d ? (
        loading ? (
          <Loading />
        ) : null
      ) : (
        <>
          {d.payment_reviews > 0 && (
            <p className="notice">
              <a href="/admin/orders?status=review">
                有 {d.payment_reviews} 笔异常收款等待人工退款处理
              </a>
            </p>
          )}
          <div className="metrics">
            {[
              ["今日收入", "today"],
              ["本月收入", "month"],
              ["累计订单收入", "total"],
            ].map(([title, key]) => (
              <Metric
                key={key}
                title={title}
                value={
                  income.data
                    ? `¥${(income.data.income[key] / 100).toFixed(2)}`
                    : "—"
                }
                caption="已支付订单 · HKT"
                icon={Activity}
              />
            ))}

            <Metric
              title="总用户"
              value={d.total}
              caption={`${d.members} 位普通用户 · 含管理员`}
              icon={Users}
            />
            <Metric
              title="今日新增"
              value={d.today}
              caption="今日创建的账户 · HKT"
              icon={UserPlus}
              tone="mint"
            />
            <Metric
              title="有效登录会话"
              value={d.sessions}
              caption="尚未过期的登录授权"
              icon={Monitor}
              tone="purple"
            />
            <Metric
              title="正常账户"
              value={d.active}
              caption={`${d.disabled} 个账户已停用`}
              icon={ShieldCheck}
              tone="amber"
            />
            <Metric
              title="当前邮件队列"
              value={d.mail_queue}
              caption="待发送及发送中的邮件"
              icon={Mail}
            />
          </div>
          <div className="metrics">
            <Metric
              title="待处理工单"
              value={d.pending_tickets}
              caption="等待管理员回复"
              icon={FileText}
            />
            <Metric
              title="月总流量"
              value={formatTraffic(d.month_traffic)}
              caption="所有节点本月上传 + 下载 · 未乘倍率"
              icon={Activity}
            />
            <Metric
              title="当前总节点数"
              value={d.total_nodes}
              caption="已添加的节点 · 含停用节点"
              icon={Server}
            />
            <Metric
              title="当前服务队列"
              value={d.service_queue}
              caption="服务器安装及被控更新任务"
              icon={RefreshCw}
            />
          </div>
          {dohEnabled && (
            <div className="metrics doh-metrics">
              <Metric
                title="今日 DNS 查询"
                value={doh.data?.today.queries ?? "—"}
                caption="私有 DoH · HKT"
                icon={Globe}
              />
              <Metric
                title="DNS 解析成功率"
                value={
                  doh.data?.today.queries
                    ? `${((doh.data.today.successes / doh.data.today.queries) * 100).toFixed(2)}%`
                    : "—"
                }
                caption="今日 NOERROR / 全部请求"
                icon={Activity}
              />
              <Metric
                title="待处理 DoH 告警"
                value={doh.data?.open_alerts ?? "—"}
                caption="共享或滥用异常"
                icon={ShieldCheck}
              />
            </div>
          )}
          <div
            className={
              "overview-grid" + (dohEnabled ? " doh-overview-grid" : "")
            }
          >
            <section className="card growth-card">
              <div className="card-heading">
                <div>
                  <h2>收入概览</h2>
                  <p>每日已支付订单金额 · 元</p>
                </div>
                <span className="subtle-chip">最近 7 天 · HKT</span>
              </div>
              <div className="chart-summary">
                <strong>
                  ¥{(d.trend.reduce((a, b) => a + b.count, 0) / 100).toFixed(2)}
                </strong>
                <span>
                  <i />
                  近七天收入
                </span>
              </div>
              <Chart data={d.trend} />
            </section>
            {dohEnabled && <DohTrend data={doh.data} />}
          </div>
          <div className="overview-bottom">
            <section className="card">
              <div className="card-heading">
                <div>
                  <h2>最近加入</h2>
                  <p>最新创建的账户</p>
                </div>
                <button
                  className="text-button"
                  onClick={() => navigate("/admin/users")}
                >
                  查看全部
                  <ArrowRight size={15} />
                </button>
              </div>
              <UserTable items={d.recent} />
            </section>
            <section className="card system-card">
              <div className="card-heading">
                <h2>工作空间状态</h2>
                <span className="status-text">
                  <i />
                  运行中
                </span>
              </div>
              <div className="system-row">
                <span className="system-icon">
                  <UserPlus size={18} />
                </span>
                <div>
                  <b>开放注册</b>
                  <small>新用户访问权限</small>
                </div>
                <Badge tone={d.registration_open ? "green" : "neutral"}>
                  {d.registration_open ? "已开放" : "已关闭"}
                </Badge>
              </div>
              <div className="system-row">
                <span className="system-icon">
                  <ShieldCheck size={18} />
                </span>
                <div>
                  <b>操作记录</b>
                  <small>最近 24 小时</small>
                </div>
                <strong>{d.events}</strong>
              </div>
              <div className="system-row">
                <span className="system-icon">
                  <Activity size={18} />
                </span>
                <div>
                  <b>数据服务</b>
                </div>
                <CheckCircle2 size={18} className="green-text" />
              </div>
              {dohEnabled && (
                <div className="system-row">
                  <span className="system-icon">
                    <Globe size={18} />
                  </span>
                  <div>
                    <b>私有 DoH</b>
                    <small>
                      {doh.data
                        ? `待写入 ${doh.data.queued} 条 · 今日丢弃 ${doh.data.today.dropped} 次`
                        : doh.error
                          ? "状态读取失败"
                          : "正在读取状态"}
                    </small>
                  </div>
                  <Badge tone={doh.data?.ready ? "green" : "neutral"}>
                    {doh.data?.ready ? "已接入" : doh.data ? "待接入" : "—"}
                  </Badge>
                </div>
              )}
              <div className="system-foot">
                <span>身份与访问</span>
                <span>v{d.version}</span>
              </div>
            </section>
          </div>
        </>
      )}
    </>
  );
}
function CreateUser({ close, done }: { close: () => void; done: () => void }) {
  const [name, setName] = useState(""),
    [email, setEmail] = useState(""),
    [password, setPassword] = useState(""),
    [error, setError] = useState(""),
    [busy, setBusy] = useState(false);
  return (
    <Dialog title="创建用户" close={close}>
      <p className="dialog-description">
        为新用户创建普通账户，创建后即可登录用户中心。
      </p>
      <form
        className="stack-form"
        onSubmit={async (e) => {
          e.preventDefault();
          setBusy(true);
          setError("");
          try {
            await api("/admin/users", "POST", { name, email, password });
            done();
          } catch (e) {
            setError((e as Error).message);
          } finally {
            setBusy(false);
          }
        }}
      >
        <Notice text={error} />
        <Field label="昵称">
          <input
            value={name}
            required
            minLength={2}
            maxLength={32}
            onChange={(e) => setName(e.target.value)}
          />
        </Field>
        <Field label="邮箱地址">
          <input
            type="email"
            value={email}
            autoComplete="off"
            required
            maxLength={254}
            onChange={(e) => setEmail(e.target.value)}
          />
        </Field>
        <Field label="初始密码" hint="至少 12 位字符，请通过安全方式交给用户。">
          <PasswordInput
            value={password}
            onChange={setPassword}
            label="初始密码"
            auto="new-password"
          />
        </Field>
        <div className="dialog-actions">
          <button type="button" className="secondary" onClick={close}>
            取消
          </button>
          <button className="primary" disabled={busy}>
            {busy ? "正在创建…" : "创建账户"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
function UsersPage({ notify }: { notify: (s: string) => void }) {
  const [size, S] = usePageSize("users");
  const [q, setQ] = useState(""),
    [search, setSearch] = useState(""),
    [status, setStatus] = useState("all"),
    [page, setPage] = useState(1),
    [create, setCreate] = useState(false),
    [target, setTarget] = useState<User | null>(null),
    [busy, setBusy] = useState(false),
    [actionError, setActionError] = useState("");
  useEffect(() => {
    const t = setTimeout(() => {
      setSearch(q);
      setPage(1);
    }, 250);
    return () => clearTimeout(t);
  }, [q]);
  const { data, error, refresh } = useUserSearch<Page<User>>(
    "admin", search, `?status=${status}&page=${page}&page_size=${size}`,
  );
  const loading = !data && !error;
  return (
    <>
      <PageHeading title="用户管理">
        <button className="primary" onClick={() => setCreate(true)}>
          <Plus size={18} />
          创建用户
        </button>
      </PageHeading>
      <section className="card">
        <div className="list-toolbar">
          <div className="search-field">
            <Search size={18} />
            <input
              aria-label="搜索用户"
              placeholder="搜索昵称、邮箱或订阅链接"
              maxLength={2048}
              autoComplete="off"
              spellCheck={false}
              value={q}
              onChange={(e) => setQ(e.target.value)}
            />
          </div>
          <select
            aria-label="账户状态筛选"
            value={status}
            onChange={(e) => {
              setStatus(e.target.value);
              setPage(1);
            }}
          >
            <option value="all">全部状态</option>
            <option value="active">正常账户</option>
            <option value="disabled">已停用</option>
          </select>
          <button
            className="icon-btn bordered"
            aria-label="刷新用户列表"
            onClick={refresh}
            disabled={loading}
          >
            <RefreshCw size={17} />
          </button>
        </div>
        <Notice text={error} />
        {!data && loading ? (
          <Loading />
        ) : (
          data && (
            <>
              <UserTable
                items={data.items}
                actions={(u) =>
                  u.role === "admin" ? (
                    <span className="muted small">管理员保护</span>
                  ) : (
                    <button
                      className={
                        "text-button " + (u.enabled ? "danger-text" : "")
                      }
                      onClick={() => {
                        setTarget(u);
                        setActionError("");
                      }}
                    >
                      {u.enabled ? "停用" : "恢复"}
                    </button>
                  )
                }
              />
              <Pager
                page={page}
                total={data.total}
                size={data.page_size}
                onSize={(n) => {
                  S(n);
                  setPage(1);
                }}
                onChange={setPage}
              />
            </>
          )
        )}
      </section>
      {create && (
        <CreateUser
          close={() => setCreate(false)}
          done={() => {
            setCreate(false);
            refresh();
            notify("用户已创建");
          }}
        />
      )}
      {target && (
        <Dialog
          title={target.enabled ? "停用用户账户" : "恢复用户账户"}
          close={() => setTarget(null)}
        >
          <p className="dialog-description">
            {target.enabled
              ? `停用后，${target.name} 将立即退出所有登录会话，无法再次登录。`
              : `恢复后，${target.name} 可以重新登录。`}
          </p>
          <Notice text={actionError} />
          <div className="dialog-actions">
            <button className="secondary" onClick={() => setTarget(null)}>
              取消
            </button>
            <button
              className={target.enabled ? "danger-button" : "primary"}
              disabled={busy}
              onClick={async () => {
                setBusy(true);
                try {
                  await api(`/admin/users/${target.id}/status`, "POST", {
                    enabled: !target.enabled,
                  });
                  setTarget(null);
                  refresh();
                  notify("账户状态已更新");
                } catch (e) {
                  setActionError((e as Error).message);
                } finally {
                  setBusy(false);
                }
              }}
            >
              {busy ? "处理中…" : "确认" + (target.enabled ? "停用" : "恢复")}
            </button>
          </div>
        </Dialog>
      )}
    </>
  );
}
const actionNames: Record<string, string> = {
  "support.user.view": "客服查看用户",
  "subscription.rule.save": "保存订阅告警规则",
  "subscription.rule.delete": "删除订阅告警规则",
  "subscription.alert.trigger": "触发订阅告警",
  "subscription.alert.handle": "处理订阅告警",
  "support.ticket.reply": "客服回复工单",
  "support.ticket.close": "客服关闭工单",
  "ticket.auto_close": "工单自动关闭",
  "subscription.rotate": "重置订阅与节点密码",
  "grant.revoke": "撤销套餐",
  "grant.assign": "开通套餐",
  "plan.update": "修改套餐",
  "plan.create": "创建套餐",
  "plan.delete": "删除套餐",
  "node.delete": "删除节点",
  "node.update": "修改节点",
  "node.create": "创建节点",
  "server.rebind": "更新 SSH 指纹",
  "server.deploy": "安装被控",
  "server.delete": "删除服务器",
  "server.engine_restart": "重启指定内核",
  "metered.limits": "修改按量消费保护",
  "server.update": "修改服务器",
  "server.create": "添加服务器",
  "account.register": "用户注册",
  "account.login": "账户登录",
  "account.login_email": "邮箱验证码登录",
  "telegram.bind": "绑定 Telegram",
  "telegram.unbind": "解除 Telegram 绑定",
  "telegram.settings": "更新 Telegram 设置",
  "telegram.ticket_reply": "Telegram 回复工单",
  "account.profile": "更新个人资料",
  "account.password": "修改账户密码",
  "account.revoke_all": "退出全部会话",
  "admin.create_user": "创建用户",
  "admin.user_settings": "修改用户设置",
  "admin.assign_order": "分配用户订单",
  "admin.subscription_rotate": "管理员重置订阅与节点密码",
  "admin.traffic_reset": "管理员重置用户流量",
  "admin.user_delete": "删除用户并撤销授权",
  "admin.enable_user": "恢复用户",
  "admin.disable_user": "停用用户",
  "site.settings": "更新站点设置",
  "order.manual.paid": "人工确认收款",
  "order.manual.cancelled": "人工取消订单",
  "withdrawal.create": "申请提现",
  "withdrawal.settle": "处理提现",
  "order.topup": "余额充值到账",
};
function AuditPage() {
  const [size, S] = usePageSize("audit");
  const [filters, setFilters] = useState({
    q: "",
    action: "",
    from: "",
    to: "",
  });
  const [query, setQuery] = useState("");
  const [page, setPage] = useState(1);
  const { data, error, loading, refresh } = useRemote<
    Page<Audit> & { actions: string[] }
  >(`/admin/audit?page=${page}&page_size=${size}&${query}`);
  return (
    <>
      <PageHeading title="操作记录" description="记录保留最近 90 天。">
        <button className="secondary" onClick={refresh} disabled={loading}>
          <RefreshCw size={16} />
          刷新记录
        </button>
      </PageHeading>
      <section className="card">
        <form
          className="toolbar patch-filters"
          onSubmit={(e) => {
            e.preventDefault();
            setPage(1);
            setQuery(
              new URLSearchParams(
                Object.entries(filters).filter(([, v]) => v),
              ).toString(),
            );
          }}
        >
          <input
            aria-label="搜索操作记录"
            placeholder="操作人、邮箱、IP、事件或目标编号"
            value={filters.q}
            maxLength={200}
            onChange={(e) => setFilters({ ...filters, q: e.target.value })}
          />
          <select
            aria-label="筛选操作类型"
            value={filters.action}
            onChange={(e) => setFilters({ ...filters, action: e.target.value })}
          >
            <option value="">全部操作</option>
            {data?.actions.map((v) => (
              <option key={v} value={v}>
                {actionNames[v] || v}
              </option>
            ))}
          </select>
          <input
            aria-label="操作记录开始日期"
            type="date"
            value={filters.from}
            onChange={(e) => setFilters({ ...filters, from: e.target.value })}
          />
          <input
            aria-label="操作记录结束日期"
            type="date"
            min={filters.from || undefined}
            value={filters.to}
            onChange={(e) => setFilters({ ...filters, to: e.target.value })}
          />
          <button className="primary">筛选</button>
          <button
            type="button"
            className="secondary"
            onClick={() => {
              setFilters({ q: "", action: "", from: "", to: "" });
              setQuery("");
              setPage(1);
            }}
          >
            重置
          </button>
        </form>
        <Notice text={error} />
        {!data && loading ? (
          <Loading />
        ) : (
          data && (
            <>
              <div className="table-scroll">
                <table>
                  <thead>
                    <tr>
                      <th>操作事件</th>
                      <th>操作人</th>
                      <th>来源 IP</th>
                      <th>发生时间</th>
                    </tr>
                  </thead>
                  <tbody>
                    {data.items.map((a) => (
                      <tr key={a.id}>
                        <td>
                          <div className="event-cell">
                            <span className="event-icon">
                              <Activity size={15} />
                            </span>
                            <div>
                              <b>{actionNames[a.action] || a.action}</b>
                              {a.details?.reason && (
                                <small>{a.details.reason}</small>
                              )}
                              {a.details?.reference && (
                                <small>凭证：{a.details.reference}</small>
                              )}
                              <small>
                                {a.target_id
                                  ? `关联记录 #${a.target_id}`
                                  : "站点配置"}
                              </small>
                            </div>
                          </div>
                        </td>
                        <td>
                          <div className="cell-lines">
                            <b>{a.actor_name || "系统"}</b>
                            <small>{a.actor_email || "—"}</small>
                          </div>
                        </td>
                        <td className="mono small">{a.ip}</td>
                        <td className="table-date">{date(a.created_at)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
                {!data.items.length && (
                  <div className="empty">
                    <FileText size={30} />
                    <b>暂无操作记录</b>
                    <p>账户和管理操作将在这里显示。</p>
                  </div>
                )}
              </div>
              <Pager
                page={page}
                total={data.total}
                size={data.page_size}
                onSize={(n) => {
                  S(n);
                  setPage(1);
                }}
                onChange={setPage}
              />
            </>
          )
        )}
      </section>
    </>
  );
}
function SettingsPage({
  notify,
  onSaved,
}: {
  notify: (s: string) => void;
  onSaved: () => void;
}) {
  const { data, error, refresh } = useRemote<SettingsData>("/admin/settings");
  const [form, setForm] = useState<SettingsData | null>(null),
    [busy, setBusy] = useState(false),
    [err, setErr] = useState("");
  useEffect(() => {
    if (data) setForm(data);
  }, [data]);
  return (
    <>
      <PageHeading title="站点设置" />
      <Notice text={error} />
      {!form ? (
        <Loading />
      ) : (
        <Masonry className="general-settings-grid">
          <section className="card settings-card">
            <form
              onSubmit={async (e) => {
                e.preventDefault();
                setBusy(true);
                setErr("");
                try {
                  const v = await api<SettingsData>(
                    "/admin/settings",
                    "PUT",
                    form,
                  );
                  setForm(v);
                  onSaved();
                  notify("站点设置已保存");
                } catch (e) {
                  setErr((e as Error).message);
                } finally {
                  setBusy(false);
                }
              }}
            >
              <div className="section-title">
                <Globe size={20} />
                <div>
                  <h2>基本信息</h2>
                  <p>这些信息会展示在登录页和用户中心</p>
                </div>
              </div>
              <Field label="站点名称">
                <input
                  value={form.site_name}
                  required
                  minLength={2}
                  maxLength={32}
                  onChange={(e) =>
                    setForm({ ...form, site_name: e.target.value })
                  }
                />
              </Field>
              <div className="toggle-row">
                <div>
                  <b>启用站点服务条款</b>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-label="启用站点服务条款"
                  aria-checked={!!form.tos_enabled}
                  className={"toggle " + (form.tos_enabled ? "on" : "")}
                  onClick={() =>
                    setForm({ ...form, tos_enabled: !form.tos_enabled })
                  }
                >
                  <span />
                </button>
              </div>
              <Field
                label="用户条款（TOS）URL"
                hint="留空使用内置条款，商家名随站点名称更新。可填写自定义 HTTPS 页面。"
              >
                <input
                  type="url"
                  value={form.tos_url === "/terms" ? "" : form.tos_url || ""}
                  placeholder={location.origin + "/terms"}
                  maxLength={2048}
                  onChange={(e) =>
                    setForm({ ...form, tos_url: e.target.value })
                  }
                />
              </Field>
              <a
                className="text-button"
                href="/terms"
                target="_blank"
                rel="noopener noreferrer"
              >
                预览内置服务条款
              </a>
              <Field
                label="用户公告"
                hint="最多 500 个字符，留空则不显示公告。"
              >
                <textarea
                  rows={5}
                  maxLength={500}
                  placeholder="写下你想告诉用户的消息…"
                  value={form.announcement}
                  onChange={(e) =>
                    setForm({ ...form, announcement: e.target.value })
                  }
                />
              </Field>
              <div className="toggle-row">
                <div>
                  <b>允许新用户注册</b>
                  <p>关闭后不影响已有用户登录</p>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-label="允许新用户注册"
                  aria-checked={form.registration_open}
                  className={"toggle " + (form.registration_open ? "on" : "")}
                  onClick={() =>
                    setForm({
                      ...form,
                      registration_open: !form.registration_open,
                    })
                  }
                >
                  <span />
                </button>
              </div>
              <Notice text={err} />
              <div className="settings-actions">
                <button
                  type="button"
                  className="secondary"
                  onClick={() => {
                    setErr("");
                    refresh();
                  }}
                >
                  重新加载
                </button>
                <button className="primary" disabled={busy}>
                  <Check size={17} />
                  {busy ? "正在保存…" : "保存设置"}
                </button>
              </div>
            </form>
          </section>
          <OperationsSettings appearance />
          <aside className="card info-card">
            <div className="info-icon">
              <ShieldCheck size={23} />
            </div>
            <h3>设置说明</h3>
            <p>保存后即时生效，修改记录可在操作记录中查看。</p>
          </aside>
        </Masonry>
      )}
    </>
  );
}

export default function AdminScreen({
  user,
  site,
  path,
  notify,
  loadSite,
  onUser,
  reset,
  logout,
}: {
  user: User;
  site: Public;
  path: string;
  notify: (s: string) => void;
  loadSite: () => void;
  onUser: (u: User) => void;
  reset: () => void;
  logout: () => void;
}) {
  const doh = useRemote<DohSettings>("/admin/doh");
  useEffect(() => {
    const refresh = () => doh.refresh();
    window.addEventListener("astriva:doh-settings", refresh);
    window.addEventListener("focus", refresh);
    return () => {
      window.removeEventListener("astriva:doh-settings", refresh);
      window.removeEventListener("focus", refresh);
    };
  }, [doh.refresh]);
  useEffect(() => {
    if (path === "/admin/doh/service") {
      navigate("/admin/doh/providers");
      return;
    }
    if (![...adminNav, ...dohNav].some((n) => n.path === path))
      navigate("/app");
  }, [path]);
  return (
    <Shell
      user={user}
      site={site}
      path={path}
      logout={logout}
      nav={adminNav}
      extraNav={doh.data?.enabled ? { title: "DoH", items: dohNav } : undefined}
    >
      {path === "/admin/subscription-logs" ? (
        <SubscriptionLogsPage />
      ) : path === "/admin/subscription-firewall" ? (
        <SubscriptionAccess />
      ) : path === "/admin/subscription-alerts" ? (
        <SubscriptionAlertsPage />
      ) : path === "/admin/doh/firewall" ? (
        <DohFirewallPage />
      ) : path === "/admin/doh/logs" ? (
        <DohLogsPage />
      ) : path === "/admin/doh/alerts" ? (
        <DohAlertsPage />
      ) : path === "/admin/doh/service" ? (
        <DohProvidersPage />
      ) : path === "/admin/doh/records" ? (
        <DohRecordsPage />
      ) : path === "/admin/doh/providers" ? (
        <DohProvidersPage />
      ) : path === "/admin/update" ? (
        <MaintenancePage />
      ) : path === "/admin/recovery" ? (
        <MaintenancePage recovery />
      ) : path === "/admin/tickets" ? (
        <TicketsPage admin />
      ) : path === "/admin/documents" ? (
        <DocumentsPage admin />
      ) : path === "/admin/payments" ? (
        <PaymentsPage />
      ) : path === "/admin/coupons" ? (
        <CouponsPage />
      ) : path === "/admin/access-rules" ? (
        <AccessRulesPage />
      ) : path === "/admin/servers" ? (
        <ServersPage />
      ) : path === "/admin/nodes" ? (
        <NodesPage />
      ) : path === "/admin/plans" ? (
        <PlansPage />
      ) : path === "/admin/orders" ? (
        <OrdersPage admin />
      ) : path === "/admin" ? (
        <>
          <Overview user={user} dohEnabled={!!doh.data?.enabled} />
          <IncomeOverview />
          <Communications />
        </>
      ) : path === "/admin/users" ? (
        <MembersPage />
      ) : path === "/admin/audit" ? (
        <AuditPage />
      ) : path === "/admin/settings" ? (
        <SettingsTabs
          basic={<SettingsPage notify={notify} onSaved={loadSite} />}
        />
      ) : path.endsWith("/security") ? (
        <>
          <SecurityPage
            user={user}
            onUser={onUser}
            notify={notify}
            onLogout={reset}
            emailChange={<EmailChange />}
          />
        </>
      ) : null}
    </Shell>
  );
}
