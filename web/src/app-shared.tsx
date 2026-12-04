import {
  Activity,
  AlertCircle,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ExternalLink,
  Eye,
  EyeOff,
  FileText,
  Gift,
  Layers,
  LayoutDashboard,
  LockKeyhole,
  LogOut,
  Mail,
  Menu,
  Network,
  Settings,
  ShieldCheck,
  ShoppingBag,
  SlidersHorizontal,
  UserRound,
  Users,
  Wallet,
  X,
} from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { ThemeButton } from "./operations";
import { PageSize } from "./pagination";
import { TelegramGuide } from "./telegram";
import { hongKongYear } from "./time";
import { SoftwareCredit } from "./software-credit";

export type User = {
  id: number;
  email: string;
  name: string;
  role: "admin" | "user" | "support";
  enabled: boolean;
  created_at: string;
  last_login_at: string | null;
};
export type Public = {
  tos_enabled?: boolean;
  tos_url?: string;
  appearance?: { theme: string; icon: string };
  site_name: string;
  registration_open: boolean;
  security?: {
    email_verification: boolean;
    invite_required: boolean;
    email_whitelist: string[];
    image_captcha_enabled: boolean;
    captcha_provider?: "turnstile" | "recaptcha_v2" | "recaptcha_v3";
    captcha_site_key?: string;
    turnstile_enabled: boolean;
    turnstile_login: boolean;
    turnstile_register: boolean;
    turnstile_site_key: string;
    turnstile_recovery: boolean;
    password_recovery: boolean;
    email_login: boolean;
  };
};
export type SettingsData = Public & { version: number; announcement: string };
export type Auth = { user: User; csrf: string };
export type Page<T> = {
  items: T[];
  total: number;
  page: number;
  page_size: number;
};
export type Session = {
  id: string;
  ip: string;
  user_agent: string;
  created_at: string;
  expires_at: string;
  current: boolean;
};
export type Audit = {
  id: number;
  action: string;
  details?: { reason?: string; reference?: string };
  actor_name: string | null;
  actor_email: string | null;
  target_id: number | null;
  ip: string;
  created_at: string;
};
export type Stats = {
  doh_enabled: boolean;
  mail_queue: number;
  total_nodes: number;
  service_queue: number;
  payment_reviews: number;
  total: number;
  pending_tickets: number;
  month_traffic: number;
  members: number;
  active: number;
  disabled: number;
  today: number;
  sessions: number;
  events: number;
  registration_open: boolean;
  trend: { day: string; count: number }[];
  recent: User[];
  version: string;
  uptime_seconds: number;
};
export let csrf = "";
export class ApiError extends Error {
  constructor(
    message: string,
    public status: number,
  ) {
    super(message);
  }
}
export async function api<T>(
  path: string,
  method = "GET",
  body?: unknown,
): Promise<T> {
  const response = await fetch("/api" + path, {
    method,
    headers: {
      "Content-Type":
        body instanceof Blob ? "application/octet-stream" : "application/json",
      "X-Requested-With": "Astriva",
      ...(csrf ? { "X-CSRF-Token": csrf } : {}),
    },
    credentials: "same-origin",
    body:
      body === undefined
        ? undefined
        : body instanceof Blob
          ? body
          : JSON.stringify(body),
  });
  const value = await response
    .json()
    .catch(() => ({ error: "请求未完成，请检查输入或稍后重试" }));
  if (!response.ok) {
    if (response.status === 401 && !["/login", "/register"].includes(path))
      window.dispatchEvent(new Event("astriva:logout"));
    throw new ApiError(value.error || "请求未完成", response.status);
  }
  return value;
}
export function navigate(path: string) {
  history.pushState({}, "", path);
  window.dispatchEvent(new Event("popstate"));
  window.scrollTo(0, 0);
}
export function usePath() {
  const [p, set] = useState(location.pathname);
  useEffect(() => {
    const fn = () => set(location.pathname);
    window.addEventListener("popstate", fn);
    return () => window.removeEventListener("popstate", fn);
  }, []);
  return p;
}
export function useRemote<T>(path: string) {
  const [data, set] = useState<T | null>(null),
    [error, setError] = useState(""),
    [loading, setLoading] = useState(true),
    [tick, bump] = useState(0);
  useEffect(() => {
    let active = true;
    setLoading(true);
    setError("");
    api<T>(path)
      .then((v) => {
        if (active) set(v);
      })
      .catch((e) => {
        if (active) setError(e.message);
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [path, tick]);
  return { data, error, loading, refresh: () => bump((x) => x + 1) };
}
export const date = (value: string | null, short = false) =>
  value
    ? new Intl.DateTimeFormat(
        "zh-CN",
        short
          ? { month: "2-digit", day: "2-digit" }
          : {
              month: "2-digit",
              day: "2-digit",
              hour: "2-digit",
              minute: "2-digit",
              hour12: false,
            },
      ).format(new Date(value))
    : "尚未登录";
export function Logo({
  name = "Astriva",
  light = false,
}: {
  name?: string;
  light?: boolean;
}) {
  return (
    <div className={"brand " + (light ? "light" : "")}>
      <img
        className="site-logo"
        src={document.documentElement.dataset.icon || "/logo.svg"}
        alt=""
      />
      <span>{name}</span>
    </div>
  );
}
export function Avatar({
  user,
  large = false,
}: {
  user: Pick<User, "name" | "id">;
  large?: boolean;
}) {
  return (
    <span className={"avatar shade-" + (user.id % 4) + (large ? " large" : "")}>
      {user.name.slice(0, 1).toUpperCase()}
    </span>
  );
}
export function Badge({
  children,
  tone = "green",
}: {
  children: ReactNode;
  tone?: string;
}) {
  return <span className={"badge " + tone}>{children}</span>;
}
export function Notice({ text }: { text: string }) {
  return text ? (
    <div className="error-note" role="alert">
      <AlertCircle size={17} />
      {text}
    </div>
  ) : null;
}
export function Loading() {
  return (
    <div className="loading">
      <span className="spinner" />
      正在加载…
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
      {children}
      {hint && <small>{hint}</small>}
    </label>
  );
}
export function PasswordInput({
  value,
  onChange,
  label = "密码",
  auto = "current-password",
}: {
  value: string;
  onChange: (v: string) => void;
  label?: string;
  auto?: string;
}) {
  const [show, set] = useState(false);
  return (
    <div className="password-input">
      <LockKeyhole size={18} />
      <input
        aria-label={label}
        type={show ? "text" : "password"}
        autoComplete={auto}
        required
        maxLength={128}
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={
          label.startsWith("确认")
            ? "请再次输入密码"
            : auto === "new-password"
              ? "至少 12 位字符"
              : "请输入密码"
        }
      />
      <button
        type="button"
        className="icon-btn"
        aria-label={show ? "隐藏密码" : "显示密码"}
        onClick={() => set(!show)}
      >
        {show ? <EyeOff size={18} /> : <Eye size={18} />}
      </button>
    </div>
  );
}
export function Dialog({
  title,
  children,
  close,
}: {
  title: string;
  children: ReactNode;
  close: () => void;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    ref.current?.showModal();
    return () => ref.current?.close();
  }, []);
  return (
    <dialog
      ref={ref}
      onCancel={(e) => {
        e.preventDefault();
        close();
      }}
    >
      <div className="dialog-heading">
        <h2>{title}</h2>
        <button className="icon-btn" onClick={close} aria-label="关闭">
          <X size={20} />
        </button>
      </div>
      {children}
    </dialog>
  );
}
export function Pager({
  page,
  total,
  size,
  onChange,
  onSize,
}: {
  onSize?: (n: number) => void;
  page: number;
  total: number;
  size: number;
  onChange: (n: number) => void;
}) {
  const pages = Math.max(1, Math.ceil(total / size));
  return (
    <div className="pager">
      <span>共 {total} 条记录</span>
      {onSize && <PageSize size={size} change={onSize} />}
      <div>
        <button
          className="icon-btn bordered"
          disabled={page <= 1}
          onClick={() => onChange(page - 1)}
          aria-label="上一页"
        >
          <ChevronLeft size={17} />
        </button>
        <span>
          {page} / {pages}
        </span>
        <button
          className="icon-btn bordered"
          disabled={page >= pages}
          onClick={() => onChange(page + 1)}
          aria-label="下一页"
        >
          <ChevronRight size={17} />
        </button>
      </div>
    </div>
  );
}

export const userNav = [
  { path: "/app", name: "我的账户", icon: LayoutDashboard },
  { path: "/app/subscription", name: "我的订阅", icon: Network },
  { path: "/app/plans", name: "购买套餐", icon: Layers },
  { path: "/app/orders", name: "我的订单", icon: ShoppingBag },
  { path: "/app/traffic", name: "流量明细", icon: Activity },
  { path: "/app/tickets", name: "我的工单", icon: Mail },
  { path: "/app/documents", name: "使用文档", icon: FileText },
  { path: "/app/wallet", name: "我的余额", icon: Wallet },
  { path: "/app/invitations", name: "我的邀请", icon: Gift },

  { path: "/app/security", name: "账户安全", icon: ShieldCheck },
];
export function Shell({
  user,
  site,
  path,
  logout,
  children,
  nav = userNav,
  extraNav,
}: {
  nav?: typeof userNav;
  extraNav?: { title: string; items: typeof userNav };
  user: User;
  site: Public;
  path: string;
  logout: () => void;
  children: ReactNode;
}) {
  const [mobile, setMobile] = useState(false);
  const admin = path.startsWith("/admin");
  const support = path.startsWith("/support");
  const title =
    [...nav, ...(extraNav?.items || [])].find((n) => n.path === path)?.name ||
    "控制台";
  useEffect(() => setMobile(false), [path]);
  return (
    <div className="app-shell">
      {mobile && (
        <button
          className="mobile-scrim"
          aria-label="关闭导航"
          onClick={() => setMobile(false)}
        />
      )}
      <aside className={"sidebar " + (mobile ? "open" : "")}>
        <a
          href={admin ? "/admin" : support ? "/support" : "/app"}
          onClick={(e) => {
            e.preventDefault();
            navigate(admin ? "/admin" : support ? "/support" : "/app");
          }}
        >
          <Logo name={site.site_name} />
        </a>
        <div className="workspace">
          <div className="workspace-icon">
            {admin ? <SlidersHorizontal size={18} /> : <UserRound size={18} />}
          </div>
          <div>
            <b>{admin ? "管理后台" : support ? "客服后台" : "用户中心"}</b>
          </div>
          <ChevronDown size={14} />
        </div>
        <div className="nav-label">
          {admin || support ? "工作空间" : "我的空间"}
        </div>
        <nav>
          {nav.map((n) => (
            <button
              key={n.path}
              className={"nav-item " + (path === n.path ? "active" : "")}
              onClick={() => navigate(n.path)}
              aria-current={path === n.path ? "page" : undefined}
            >
              <n.icon size={19} />
              <span>{n.name}</span>
              {path === n.path && <span className="nav-dot" />}
            </button>
          ))}
        </nav>
        {!!extraNav?.items.length && (
          <div className="nav-extra">
            <div className="nav-extra-title">{extraNav.title}</div>
            <nav aria-label={`${extraNav.title} 功能`}>
              {extraNav.items.map((n) => (
                <button
                  key={n.path}
                  className={"nav-item " + (path === n.path ? "active" : "")}
                  onClick={() => navigate(n.path)}
                  aria-current={path === n.path ? "page" : undefined}
                >
                  <n.icon size={19} />
                  <span>{n.name}</span>
                </button>
              ))}
            </nav>
          </div>
        )}
        <div className="sidebar-bottom">
          <button
            className="sidebar-account"
            onClick={() =>
              navigate(admin ? "/admin/security" : "/app/security")
            }
          >
            <Avatar user={user} />
            <span>
              <b>{user.name}</b>
              <small>
                {admin ? "系统管理员" : support ? "客服工作台" : user.email}
              </small>
            </span>
            <Settings size={16} />
          </button>
        </div>
      </aside>
      <div className="main-column">
        <header className="topbar">
          <div className="breadcrumb">
            <button
              className="icon-btn mobile-menu"
              onClick={() => setMobile(true)}
              aria-label="打开导航"
            >
              <Menu size={22} />
            </button>
            <span>{admin ? "控制台" : support ? "客服后台" : "用户中心"}</span>
            <ChevronRight size={14} />
            <strong>{title}</strong>
          </div>
          <div className="topbar-right">
            <ThemeButton />
            <span className="connection-status">
              <span className="live-dot" />
              账户服务正常
            </span>
            {(user.role === "admin" || user.role === "support") && (
              <button
                className="text-button switch-space"
                onClick={() =>
                  navigate(
                    admin || support
                      ? "/app"
                      : user.role === "support"
                        ? "/support"
                        : "/admin",
                  )
                }
              >
                {admin || support
                  ? "用户中心"
                  : user.role === "support"
                    ? "客服后台"
                    : "管理后台"}
                <ExternalLink size={14} />
              </button>
            )}
            <button
              className="icon-btn"
              aria-label="退出登录"
              title="退出登录"
              onClick={logout}
            >
              <LogOut size={18} />
            </button>
            <Avatar user={user} />
          </div>
        </header>
        <main className="content" key={path}>
          {path.startsWith("/app") && <TelegramGuide />}
          {children}
        </main>
        <footer className="app-footer">
          <span>
            © {hongKongYear()} {site.site_name}
            <SoftwareCredit />
          </span>
          <span>HKT（UTC+8）</span>
        </footer>
      </div>
    </div>
  );
}
export function PageHeading({
  title,
  description,
  children,
}: {
  title: string;
  description?: string;
  children?: ReactNode;
}) {
  return (
    <div className="page-heading">
      <div>
        <h1>{title}</h1>
        {description && <p>{description}</p>}
      </div>
      <div className="heading-actions">{children}</div>
    </div>
  );
}
export function Metric({
  title,
  value,
  caption,
  icon: Icon,
  tone = "blue",
}: {
  title: string;
  value: number | string;
  caption: string;
  icon: typeof Users;
  tone?: string;
}) {
  return (
    <div className="metric">
      <div className="metric-top">
        <span>{title}</span>
        <span className={"metric-icon " + tone}>
          <Icon size={19} />
        </span>
      </div>
      <strong>{value.toLocaleString()}</strong>
      <p>{caption}</p>
    </div>
  );
}

export function setCsrf(value: string) {
  csrf = value;
}
