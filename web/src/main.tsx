import { SecondFactorLogin, FactorChallenge } from "./two-factor";
import {
  ArrowRight,
  ArrowUpRight,
  CheckCheck,
  CheckCircle2,
  Clock,
  FileText,
  Globe,
  LockKeyhole,
  Mail,
  Monitor,
  Network,
  Radio,
  ShieldCheck,
  UserPlus,
  UserRound,
  X,
} from "lucide-react";
import React, { useEffect, useRef, useState, type FormEvent } from "react";
import { createRoot } from "react-dom/client";
import { InvitationsPage, OrdersPage, StorePage, WalletPage } from "./business";
import { ImageCaptcha, type ImageProof } from "./image-captcha";
import { Landing } from "./landing";
import {
  NetworkProvider,
  SubscriptionPage,
  SubscriptionSummary,
} from "./network";
import {
  CheckoutPage,
  DocumentsPage,
  EmailChange,
  ThemeButton,
  TicketsPage,
  TrafficPage,
} from "./operations";
import { TermsContent, TermsDialog } from "./terms";
import { hongKongYear } from "./time";
import { SoftwareCredit } from "./software-credit";
import { Recaptcha } from "./recaptcha";
import { Turnstile } from "./turnstile";

import {
  ApiError,
  Auth,
  Badge,
  Field,
  Loading,
  Logo,
  Notice,
  PageHeading,
  PasswordInput,
  Public,
  Session,
  Shell,
  User,
  api,
  date,
  navigate,
  setCsrf,
  usePath,
  useRemote,
  userNav,
} from "./app-shared";

import { SecurityPage } from "./account";
import { MaintenanceMonitor } from "./maintenance-monitor";
import "./style.css";
function AuthScreen({
  site,
  path,
  onLogin,
  onRegistered,
  onRecovered,
  info,
}: {
  site: Public;
  path: string;
  onLogin: (a: Auth) => void;
  onRegistered: () => void;
  onRecovered: () => void;
  info: string;
}) {
  const register = path === "/register",
    forgot = path === "/forgot-password",
    admin = false;
  const [email, setEmail] = useState(""),
    [emailDomain, setEmailDomain] = useState(""),
    [name, setName] = useState(""),
    [password, setPassword] = useState(""),
    [confirmation, setConfirmation] = useState(""),
    [error, setError] = useState(""),
    [busy, setBusy] = useState(false);
  const [invite, setInvite] = useState(
      new URLSearchParams(location.search).get("invite") || "",
    ),
    [emailCode, setEmailCode] = useState(""),
    [token, setToken] = useState(""),
    [challenge, setChallenge] = useState(0),
    [sending, setSending] = useState(false),
    [sent, setSent] = useState(""),
    [resendAt, setResendAt] = useState(0),
    [clock, setClock] = useState(Date.now());
  const [imageProof, setImageProof] = useState<ImageProof>({
    id: "",
    answer: "",
  });
  const [loginMethod, setLoginMethod] = useState<"password" | "email">(
    "password",
  );
  const emailLogin =
    !register &&
    !forgot &&
    loginMethod === "email" &&
    !!site.security?.email_login;
  useEffect(() => {
    if (!site.security?.email_login) setLoginMethod("password");
  }, [site.security?.email_login]);
  const [twoFactor, setTwoFactor] = useState<FactorChallenge | null>(null);
  const [termsAccepted, setTermsAccepted] = useState(true);
  const [showTerms, setShowTerms] = useState(false);
  const needsImageCaptcha = !!site.security?.image_captcha_enabled;
  const needsCaptcha = forgot
    ? site.security?.turnstile_recovery
    : register
      ? site.security?.turnstile_register
      : site.security?.turnstile_login;
  const provider = site.security?.captcha_provider ?? "turnstile";
  const scoreBased = provider === "recaptcha_v3";
  const executeGoogle = useRef<(() => Promise<string>) | null>(null);
  const requiresCheckbox = needsCaptcha && !scoreBased;
  const action = forgot ? "password_reset" : register ? "register" : "login";
  async function proofToken() {
    if (!needsCaptcha || !scoreBased) return token;
    if (!executeGoogle.current)
      throw new Error("请等待 Google 人机验证加载完成后重试。");
    return executeGoogle.current();
  }
  useEffect(() => {
    if (!resendAt) return;
    const timer = setInterval(() => setClock(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [resendAt]);
  const cooldown = Math.max(0, Math.ceil((resendAt - clock) / 1000));
  useEffect(() => {
    setTwoFactor(null);
    setEmailCode("");
    setResendAt(0);
    setChallenge((v) => v + 1);
    setError("");
    setPassword("");
    setConfirmation("");
    setSent("");
    setToken("");
    setImageProof({ id: "", answer: "" });
    setEmail("");
    setLoginMethod("password");
  }, [path]);
  const emailDomains = site.security?.email_whitelist || [];
  const restrictedEmail = register && emailDomains.length > 0;
  const selectedDomain = emailDomains.includes(emailDomain)
    ? emailDomain
    : emailDomains[0] || "";
  const requestEmail = restrictedEmail
    ? `${email.trim()}@${selectedDomain}`
    : email.trim();
  function invalid(message: string, label?: string) {
    setError(message);
    requestAnimationFrame(() => {
      if (label)
        document
          .querySelector<HTMLInputElement>(`.auth-form [aria-label="${label}"]`)
          ?.focus({ preventScroll: true });
      document
        .querySelector(".auth-form-wrap .error-note")
        ?.scrollIntoView({ block: "nearest" });
    });
    return false;
  }
  function validateRegistrationEmail() {
    if (!email.trim()) return invalid("请填写邮箱地址", "邮箱地址");
    if (restrictedEmail && /[@\s]/.test(email.trim()))
      return invalid(
        "请填写邮箱前缀，并从下拉列表选择允许的邮箱后缀",
        "邮箱地址",
      );
    if (
      requestEmail.length > 254 ||
      !/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(requestEmail)
    )
      return invalid("请填写有效的邮箱地址", "邮箱地址");
    return true;
  }
  function changeRegistrationEmail(value: string) {
    setEmailCode("");
    setSent("");
    if (restrictedEmail && value.includes("@")) {
      const parts = value.trim().split("@");
      const domain = parts[1]?.toLowerCase();
      if (parts.length === 2 && emailDomains.includes(domain)) {
        setEmail(parts[0]);
        setEmailDomain(domain);
        setError("");
        return;
      }
      invalid(
        "该邮箱后缀不在允许注册的白名单中，请选择列表中的后缀",
        "邮箱地址",
      );
    }
    setEmail(value);
  }
  async function submit(e: FormEvent) {
    e.preventDefault();
    setError("");
    if (!forgot && site.tos_enabled && !termsAccepted)
      return void invalid("请阅读并同意站点服务条款");
    if (register) {
      if (!name.trim()) return void invalid("请填写昵称", "昵称");
      if ([...name.trim()].length < 2 || [...name.trim()].length > 32)
        return void invalid("昵称需要 2–32 个字符", "昵称");
      if (!validateRegistrationEmail()) return;
      if (!password) return void invalid("请填写密码", "密码");
      const length = new TextEncoder().encode(password).length;
      if (
        length < 12 ||
        length > 128 ||
        /[\u0000-\u001f\u007f-\u009f]/.test(password)
      )
        return void invalid("密码需要 12–128 字节，且不能包含控制字符", "密码");
      if (!confirmation) return void invalid("请再次输入密码", "确认密码");
      if (password !== confirmation)
        return void invalid("两次输入的密码不一致", "确认密码");
      if (site.security?.invite_required && !invite.trim())
        return void invalid("请填写邀请码", "邀请码");
      if (site.security?.email_verification && !/^[0-9]{6}$/.test(emailCode))
        return void invalid("请填写 6 位邮箱验证码", "邮箱验证码");
      if (requiresCheckbox && !token) return void invalid("请先完成人机验证");
    }
    if (emailLogin) {
      if (!validateRegistrationEmail()) return;
      if (!/^[0-9]{6}$/.test(emailCode))
        return void invalid("请填写 6 位邮箱验证码", "邮箱验证码");
    }
    if (
      needsImageCaptcha &&
      (!imageProof.id || !/^[0-9]{6}$/.test(imageProof.answer))
    ) {
      invalid("请填写 6 位图形验证码", "图形验证码");
      return;
    }
    if ((register || forgot) && password !== confirmation) {
      setError("两次输入的密码不一致");
      return;
    }
    setBusy(true);
    try {
      const proof = await proofToken();
      if (forgot) {
        await api("/password-reset/confirm", "POST", {
          email,
          code: emailCode,
          password,
          password_confirm: confirmation,
          turnstile_token: proof,
          image_captcha: imageProof,
        });
        onRecovered();
      } else if (register) {
        await api("/register", "POST", {
          email: requestEmail,
          tos_accepted: termsAccepted,
          name,
          password,
          password_confirm: confirmation,
          invite_code: invite,
          email_code: emailCode,
          turnstile_token: proof,
          image_captcha: imageProof,
        });
        onRegistered();
      } else {
        const a = await api<Auth | FactorChallenge>(
          emailLogin ? "/login/email/confirm" : "/login",
          "POST",
          {
            email,
            ...(emailLogin ? { code: emailCode } : { password }),
            tos_accepted: termsAccepted,
            turnstile_token: proof,
            image_captcha: imageProof,
          },
        );
        if ("two_factor_required" in a) {
          setTwoFactor(a);
          setPassword("");
          setEmailCode("");
          return;
        }
        onLogin(a);
        const ticket = Number(
          new URLSearchParams(location.search).get("ticket"),
        );
        navigate(
          location.pathname === "/app/tickets" &&
            Number.isSafeInteger(ticket) &&
            ticket > 0
            ? "/app/tickets?ticket=" + ticket
            : "/app",
        );
      }
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
      setToken("");
      setChallenge((v) => v + 1);
    }
  }
  return (
    <main className="auth-layout">
      <aside className="auth-story">
        <Logo name={site.site_name} light />
        <div className="story-copy">
          <h1>账户中心</h1>
        </div>
        <div className="orbit-art" aria-hidden="true">
          <div className="orbit orbit-1" />
          <div className="orbit orbit-2" />
          <div className="orbit orbit-3" />
          <div className="orbit-core">
            <Network size={46} />
          </div>
          <span className="orbit-node node-1">
            <Globe size={23} />
          </span>
          <span className="orbit-node node-2">
            <ShieldCheck size={23} />
          </span>
          <span className="orbit-node node-3">
            <Radio size={21} />
          </span>
          <span className="orbit-dot dot-1" />
          <span className="orbit-dot dot-2" />
        </div>
      </aside>
      <section className="auth-main">
        <div className="auth-top">
          <ThemeButton />
          <span>{register || forgot ? "已经有账户？" : "还没有账户？"}</span>
          <button
            className="text-button"
            onClick={() =>
              navigate(register || forgot ? "/login" : "/register")
            }
          >
            {register || forgot ? "立即登录" : "创建账户"}
            <ArrowUpRight size={15} />
          </button>
        </div>
        <div className="auth-form-wrap">
          <div className="auth-mobile-logo">
            <Logo name={site.site_name} />
          </div>
          <div className="form-mark">
            {register ? (
              <UserPlus size={24} />
            ) : admin ? (
              <ShieldCheck size={24} />
            ) : (
              <ArrowRight size={24} />
            )}
          </div>
          <h2>
            {forgot
              ? "找回密码"
              : register
                ? "创建你的账户"
                : admin
                  ? "登录管理控制台"
                  : "欢迎回来"}
          </h2>
          {forgot && (
            <p className="muted">使用账户邮箱接收验证码，验证后设置新密码。</p>
          )}
          {info && (
            <div className="success-note">
              <CheckCircle2 size={16} />
              {info}
            </div>
          )}
          <Notice text={error} />
          {twoFactor ? (
            <SecondFactorLogin
              challenge={twoFactor.challenge}
              back={() => {
                setTwoFactor(null);
                setError("");
              }}
              done={(a) => {
                onLogin(a);
                const ticket = Number(
                  new URLSearchParams(location.search).get("ticket"),
                );
                navigate(
                  location.pathname === "/app/tickets" &&
                    Number.isSafeInteger(ticket) &&
                    ticket > 0
                    ? "/app/tickets?ticket=" + ticket
                    : "/app",
                );
              }}
            />
          ) : forgot && !site.security?.password_recovery ? (
            <div className="closed-registration">
              <Mail size={30} />
              <p>本站暂未配置找回密码邮件，请联系管理员协助恢复账户。</p>
              <button className="primary" onClick={() => navigate("/login")}>
                返回登录
              </button>
            </div>
          ) : register && !site.registration_open ? (
            <div className="closed-registration">
              <LockKeyhole size={30} />
              <h3>注册暂未开放</h3>
              <p>已有账户可以正常登录，请稍后再来。</p>
              <button className="primary" onClick={() => navigate("/login")}>
                返回登录
                <ArrowRight size={17} />
              </button>
            </div>
          ) : (
            <form onSubmit={submit} className="auth-form" noValidate={register}>
              {!register && !forgot && site.security?.email_login && (
                <div
                  className="auth-login-methods"
                  role="group"
                  aria-label="登录方式"
                >
                  {(
                    [
                      ["password", "密码登录"],
                      ["email", "邮箱验证码登录"],
                    ] as const
                  ).map(([value, label]) => (
                    <button
                      key={value}
                      type="button"
                      aria-pressed={loginMethod === value}
                      disabled={busy || sending}
                      onClick={() => {
                        if (loginMethod === value) return;
                        setLoginMethod(value);
                        setPassword("");
                        setEmailCode("");
                        setError("");
                        setSent("");
                        setToken("");
                        setImageProof({ id: "", answer: "" });
                        setChallenge((v) => v + 1);
                      }}
                    >
                      {label}
                    </button>
                  ))}
                </div>
              )}

              {register && (
                <Field label="昵称">
                  <div className="input-icon">
                    <UserRound size={18} />
                    <input
                      aria-label="昵称"
                      autoComplete="nickname"
                      placeholder="怎么称呼你"
                      value={name}
                      required
                      minLength={2}
                      maxLength={32}
                      onChange={(e) => setName(e.target.value)}
                    />
                  </div>
                </Field>
              )}
              <Field label="邮箱地址">
                <div
                  className={restrictedEmail ? "registration-email" : undefined}
                >
                  <div className="input-icon">
                    <Mail size={18} />
                    <input
                      aria-label="邮箱地址"
                      type={restrictedEmail ? "text" : "email"}
                      autoComplete="username"
                      autoCapitalize="none"
                      spellCheck={false}
                      placeholder={
                        restrictedEmail ? "邮箱前缀" : "name@example.com"
                      }
                      value={email}
                      required
                      maxLength={254}
                      onChange={(e) =>
                        register
                          ? changeRegistrationEmail(e.target.value)
                          : changeRegistrationEmail(e.target.value)
                      }
                    />
                  </div>
                  {restrictedEmail && (
                    <select
                      aria-label="邮箱后缀"
                      value={selectedDomain}
                      onChange={(e) => {
                        setEmailDomain(e.target.value);
                        setEmailCode("");
                        setSent("");
                      }}
                    >
                      {emailDomains.map((domain) => (
                        <option key={domain} value={domain}>
                          @{domain}
                        </option>
                      ))}
                    </select>
                  )}
                </div>
              </Field>
              {!emailLogin && (
                <Field
                  label={forgot ? "新密码" : "密码"}
                  hint={
                    register || forgot
                      ? "至少 12 位字符，支持字母、数字与符号。"
                      : undefined
                  }
                >
                  <PasswordInput
                    value={password}
                    onChange={setPassword}
                    label={forgot ? "新密码" : "密码"}
                    auto={
                      register || forgot ? "new-password" : "current-password"
                    }
                  />
                </Field>
              )}
              {(register || forgot) && (
                <Field label="确认密码">
                  <PasswordInput
                    label="确认密码"
                    value={confirmation}
                    onChange={setConfirmation}
                    auto="new-password"
                  />
                </Field>
              )}
              {register && (
                <Field
                  label={
                    site.security?.invite_required
                      ? "邀请码（必填）"
                      : "邀请码（可选）"
                  }
                >
                  <input
                    aria-label="邀请码"
                    required={site.security?.invite_required}
                    maxLength={64}
                    value={invite}
                    onChange={(e) => setInvite(e.target.value)}
                  />
                </Field>
              )}
              {(emailLogin ||
                forgot ||
                (register && site.security?.email_verification)) && (
                <Field label="邮箱验证码">
                  <div className="email-code-row">
                    <input
                      aria-label="邮箱验证码"
                      required
                      pattern="[0-9]{6}"
                      maxLength={6}
                      inputMode="numeric"
                      autoComplete="one-time-code"
                      value={emailCode}
                      onChange={(e) => setEmailCode(e.target.value)}
                    />
                    <button
                      type="button"
                      className="secondary"
                      disabled={
                        busy ||
                        sending ||
                        cooldown > 0 ||
                        (!register && (!email || (requiresCheckbox && !token)))
                      }
                      onClick={async () => {
                        if (register) {
                          if (!validateRegistrationEmail()) return;
                          if (
                            site.security?.invite_required &&
                            !invite.trim()
                          ) {
                            invalid("请填写邀请码", "邀请码");
                            return;
                          }
                          if (requiresCheckbox && !token) {
                            invalid("请先完成人机验证");
                            return;
                          }
                        }
                        if (
                          needsImageCaptcha &&
                          (!imageProof.id ||
                            !/^[0-9]{6}$/.test(imageProof.answer))
                        ) {
                          invalid("请填写 6 位图形验证码", "图形验证码");
                          return;
                        }
                        setSending(true);
                        setError("");
                        try {
                          const proof = await proofToken();
                          if (forgot || emailLogin) {
                            const result = await api<{ message: string }>(
                              emailLogin
                                ? "/login/email/request"
                                : "/password-reset/request",
                              "POST",
                              {
                                email,
                                turnstile_token: proof,
                                image_captcha: imageProof,
                              },
                            );
                            setSent(result.message);
                          } else {
                            await api("/register/email-code", "POST", {
                              email: requestEmail,
                              invite_code: invite,
                              turnstile_token: proof,
                              image_captcha: imageProof,
                            });
                            setSent("验证码已发送，请检查收件箱及垃圾邮件。");
                          }
                          const sentAt = Date.now();
                          setClock(sentAt);
                          setResendAt(sentAt + 60000);
                        } catch (e) {
                          setError((e as Error).message);
                        } finally {
                          setSending(false);
                          setToken("");
                          setChallenge((v) => v + 1);
                        }
                      }}
                    >
                      {sending
                        ? "正在发送…"
                        : cooldown > 0
                          ? `${cooldown} 秒后重发`
                          : "发送验证码"}
                    </button>
                  </div>
                </Field>
              )}
              {sent && (register || forgot || emailLogin) && (
                <p className="success-note">{sent}</p>
              )}
              {needsImageCaptcha && (
                <ImageCaptcha
                  key={"image:" + path + challenge}
                  action={
                    forgot ? "password_reset" : register ? "register" : "login"
                  }
                  onProof={setImageProof}
                />
              )}
              {needsCaptcha && provider !== "turnstile" && (
                <Recaptcha
                  key={provider + path + (scoreBased ? "" : challenge)}
                  sitekey={site.security?.captcha_site_key || ""}
                  scoreBased={scoreBased}
                  action={action}
                  execute={executeGoogle}
                  onToken={setToken}
                />
              )}
              {needsCaptcha && provider === "turnstile" && (
                <Turnstile
                  key={"turnstile:" + path + challenge}
                  sitekey={site.security?.turnstile_site_key || ""}
                  action={
                    forgot ? "password_reset" : register ? "register" : "login"
                  }
                  onToken={setToken}
                />
              )}
              {!forgot && site.tos_enabled && (
                <div className="terms-consent">
                  <input
                    id="terms-consent"
                    type="checkbox"
                    checked={termsAccepted}
                    onChange={(e) => setTermsAccepted(e.target.checked)}
                  />
                  <label htmlFor="terms-consent">我已阅读并同意</label>
                  <button
                    type="button"
                    className="text-button"
                    onClick={() => setShowTerms(true)}
                  >
                    站点服务条款
                  </button>
                </div>
              )}
              {showTerms && (
                <TermsDialog
                  url={site.tos_url}
                  close={() => setShowTerms(false)}
                />
              )}
              <button
                className="primary wide"
                disabled={
                  busy || sending || (!register && requiresCheckbox && !token)
                }
              >
                {busy ? <span className="spinner light-spinner" /> : null}
                {busy
                  ? "正在处理…"
                  : forgot
                    ? "重置密码"
                    : register
                      ? "创建账户"
                      : admin
                        ? "进入管理控制台"
                        : "登 录"}
                {!busy && <ArrowRight size={18} />}
              </button>
              {!register && !forgot && (
                <button
                  type="button"
                  className="text-button auth-recovery-link"
                  onClick={() => navigate("/forgot-password")}
                >
                  忘记密码？
                </button>
              )}
            </form>
          )}
        </div>
        <footer className="auth-footer">
          <span>
            © {hongKongYear()} {site.site_name}
            <SoftwareCredit />
          </span>
        </footer>
      </section>
    </main>
  );
}

function MemberHome({ user, site }: { user: User; site: Public }) {
  const { data, error } = useRemote<{ items: Session[] }>("/sessions");
  const notice = useRemote<{ announcement: string }>("/member-site");
  return (
    <>
      <PageHeading title={`你好，${user.name}`} />
      <Notice text={error || notice.error} />
      <section className="member-banner">
        <div>
          <Badge tone="mint">账户已就绪</Badge>
          <h2>{user.name}</h2>
          <p>{user.email}</p>
          <button
            className="white-button"
            onClick={() => navigate("/app/security")}
          >
            账户安全设置
            <ArrowUpRight size={17} />
          </button>
        </div>
        <div className="member-orbit" aria-hidden="true">
          <div />
          <div />
          <ShieldCheck size={73} />
          <span className="member-dot" />
        </div>
      </section>
      <div className="member-metrics">
        <div className="card member-stat">
          <span className="metric-icon mint">
            <ShieldCheck size={22} />
          </span>
          <div>
            <p>账户状态</p>
            <h3>正常使用</h3>
          </div>
        </div>
        <div className="card member-stat">
          <span className="metric-icon blue">
            <Monitor size={22} />
          </span>
          <div>
            <p>有效登录会话</p>
            <h3>
              {data ? data.items.length : "—"} <small>个</small>
            </h3>
          </div>
        </div>
        <div className="card member-stat">
          <span className="metric-icon purple">
            <Clock size={22} />
          </span>
          <div>
            <p>加入时间</p>
            <h3>{date(user.created_at, true)}</h3>
            <small>{hongKongYear(user.created_at)} 年注册</small>
          </div>
        </div>
      </div>
      <div className="member-bottom">
        <SubscriptionSummary />
        <section className="card notice-card">
          <div className="card-heading">
            <h2>站点公告</h2>
            <FileText size={18} />
          </div>
          {notice.data?.announcement ? (
            <p className="announcement">{notice.data?.announcement}</p>
          ) : (
            <div className="notice-empty">
              <CheckCheck size={27} />
              <h3>暂时没有新公告</h3>
              <p>站点发布的通知将在这里显示。</p>
            </div>
          )}
          <div className="notice-footer">
            <ShieldCheck size={15} />
            你的密码始终加密保存
          </div>
        </section>
      </div>
    </>
  );
}
function initialBrand(): Public {
  let b: { site_name?: string; icon?: string } = {};
  try {
    b = JSON.parse(
      document.querySelector<HTMLMetaElement>('meta[name="astriva-brand"]')
        ?.content || "{}",
    );
  } catch {}
  document.documentElement.dataset.icon = b.icon || "";
  const icon = document.querySelector<HTMLLinkElement>('link[rel="icon"]');
  if (icon && b.icon) icon.href = b.icon;
  return {
    site_name: b.site_name || "站点",
    registration_open: true,
    appearance: { theme: "default", icon: b.icon || "" },
  };
}

const SupportScreen = React.lazy(() => import("./support/index"));
const AdminScreen = React.lazy(() => import("./admin/index"));
class AdminBoundary extends React.Component<
  { children: React.ReactNode },
  { failed: boolean }
> {
  state = { failed: false };
  static getDerivedStateFromError() {
    return { failed: true };
  }
  render() {
    return this.state.failed ? (
      <div className="boot">
        <p role="alert">管理界面加载失败，请重新验证登录状态。</p>
        <button className="primary" onClick={() => location.reload()}>
          重新加载
        </button>
      </div>
    ) : (
      this.props.children
    );
  }
}
function App() {
  const path = usePath();
  const [auth, setAuth] = useState<Auth | null>(null),
    [ready, setReady] = useState(false),
    [site, setSite] = useState<Public>(initialBrand),
    [publicError, setPublicError] = useState(""),
    [toast, setToast] = useState(""),
    [info, setInfo] = useState("");
  function notify(message: string) {
    setToast(message);
  }
  function reset(message = "") {
    setCsrf("");
    setAuth(null);
    setInfo(message);
    navigate("/login");
  }
  function signedIn(a: Auth) {
    setCsrf(a.csrf);
    setAuth(a);
    setInfo("");
  }
  function loadSite() {
    api<Public>("/public")
      .then((v) => {
        document.documentElement.dataset.theme =
          v.appearance?.theme || "default";
        document.documentElement.dataset.icon = v.appearance?.icon || "";
        const favicon =
          document.querySelector<HTMLLinkElement>('link[rel="icon"]');
        if (favicon) favicon.href = v.appearance?.icon || "/logo.svg";
        setSite(v);
        setPublicError("");
      })
      .catch((e) => setPublicError(e.message));
  }
  useEffect(() => {
    window.addEventListener("site-settings-changed", loadSite);
    return () => window.removeEventListener("site-settings-changed", loadSite);
  }, []);
  useEffect(() => {
    loadSite();
    api<Auth>("/me")
      .then(signedIn)
      .catch(() => {})
      .finally(() => setReady(true));
    const logout = () => {
      setCsrf("");
      setAuth(null);
    };
    window.addEventListener("astriva:logout", logout);
    return () => window.removeEventListener("astriva:logout", logout);
  }, []);
  useEffect(() => {
    document.title = `${site.site_name} · ${path === "/" ? "首页" : auth ? (path.startsWith("/admin") ? "管理控制台" : path.startsWith("/support") ? "客服后台" : "用户中心") : "欢迎"}`;
  }, [site, auth, path]);
  useEffect(() => {
    if (!ready) return;
    if (auth && ["/login", "/register", "/admin/login"].includes(path))
      navigate("/app");
    else if (
      auth &&
      path.startsWith("/support") &&
      !["support", "admin"].includes(auth.user.role)
    )
      navigate("/app");
    else if (auth && path.startsWith("/admin") && auth.user.role !== "admin")
      navigate("/app");
    else if (
      auth &&
      path !== "/" &&
      path !== "/terms" &&
      path !== "/app/checkout" &&
      !path.startsWith("/admin") &&
      !path.startsWith("/support") &&
      !userNav.some((n) => n.path === path)
    )
      navigate("/app");
  }, [ready, auth, path]);
  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(""), 4000);
    return () => clearTimeout(t);
  }, [toast]);
  if (!ready)
    return (
      <div className="boot">
        <Logo name={site.site_name} />
        <Loading />
      </div>
    );
  return (
    <NetworkProvider request={api}>
      <MaintenanceMonitor />

      {publicError && (
        <div className="connection-error" role="alert">
          站点信息暂时无法加载。<button onClick={loadSite}>重试</button>
        </div>
      )}
      {path === "/" ? (
        <Landing site={site} signedIn={!!auth} />
      ) : path === "/terms" ? (
        <main className="standalone-terms card">
          <TermsContent />
        </main>
      ) : !auth ? (
        <AuthScreen
          site={site}
          path={
            path.startsWith("/admin") || path.startsWith("/support")
              ? "/login"
              : path
          }
          onLogin={signedIn}
          onRegistered={() => reset("注册成功，请使用邮箱和密码登录。")}
          onRecovered={() =>
            reset("密码已重置，原登录会话已失效，请使用新密码登录。")
          }
          info={info}
        />
      ) : ["support", "admin"].includes(auth.user.role) &&
        path.startsWith("/support") ? (
        <AdminBoundary>
          <React.Suspense
            fallback={
              <div className="boot">
                <Loading />
              </div>
            }
          >
            <SupportScreen
              user={auth.user}
              site={site}
              path={path}
              logout={async () => {
                try {
                  await api("/logout", "POST", {});
                  reset();
                } catch (e) {
                  if (e instanceof ApiError && e.status === 401) reset();
                  else notify((e as Error).message);
                }
              }}
            />
          </React.Suspense>
        </AdminBoundary>
      ) : auth.user.role === "admin" && path.startsWith("/admin") ? (
        <AdminBoundary>
          <React.Suspense
            fallback={
              <div className="boot">
                <Loading />
              </div>
            }
          >
            <AdminScreen
              user={auth.user}
              site={site}
              path={path}
              notify={notify}
              loadSite={loadSite}
              onUser={(u: User) => setAuth({ ...auth, user: u })}
              reset={reset}
              logout={async () => {
                try {
                  await api("/logout", "POST", {});
                  reset();
                } catch (e) {
                  if (e instanceof ApiError && e.status === 401) reset();
                  else notify((e as Error).message);
                }
              }}
            />
          </React.Suspense>
        </AdminBoundary>
      ) : (
        <Shell
          user={auth.user}
          site={site}
          path={path}
          logout={async () => {
            try {
              await api("/logout", "POST", {});
              reset();
            } catch (e) {
              if (e instanceof ApiError && e.status === 401) reset();
              else notify((e as Error).message);
            }
          }}
        >
          {path === "/app/checkout" ? (
            <CheckoutPage />
          ) : path === "/app/traffic" ? (
            <TrafficPage />
          ) : path === "/app/tickets" ? (
            <TicketsPage />
          ) : path === "/app/documents" ? (
            <DocumentsPage />
          ) : path === "/app/plans" ? (
            <StorePage />
          ) : path === "/app/orders" ? (
            <OrdersPage />
          ) : path === "/app/wallet" ? (
            <WalletPage />
          ) : path === "/app/invitations" ? (
            <InvitationsPage />
          ) : path === "/app/subscription" ? (
            <SubscriptionPage />
          ) : path.endsWith("/security") ? (
            <>
              <SecurityPage
                user={auth.user}
                onUser={(u) => setAuth({ ...auth, user: u })}
                notify={notify}
                onLogout={reset}
                emailChange={<EmailChange />}
              />
            </>
          ) : (
            <MemberHome user={auth.user} site={site} />
          )}
        </Shell>
      )}
      {toast && (
        <div className="toast" role="status">
          <CheckCircle2 size={18} />
          {toast}
          <button
            className="icon-btn"
            onClick={() => setToast("")}
            aria-label="关闭通知"
          >
            <X size={15} />
          </button>
        </div>
      )}
    </NetworkProvider>
  );
}
// Keep display preferences and an in-flight update monitor across the rename.
try {
  for (const storage of [localStorage, sessionStorage]) {
    for (const key of Object.keys(storage)) {
      if (!key.startsWith("yjunit-")) continue;
      const next = "astriva-" + key.slice(7);
      if (storage.getItem(next) === null) storage.setItem(next, storage.getItem(key)!);
    }
  }
} catch { /* Storage can be disabled; normal rendering should continue. */ }
createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
