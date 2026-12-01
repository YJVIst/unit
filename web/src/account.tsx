import { Masonry } from "./masonry";
import { TwoFactorAccount } from "./two-factor";
import { KeyRound, Monitor, UserRound } from "lucide-react";
import { useState, type ReactNode } from "react";
import { AutoRenewal } from "./auto-renewal";
import { TelegramAccount } from "./telegram";

import {
  Avatar,
  Badge,
  Dialog,
  Field,
  Loading,
  Notice,
  PageHeading,
  PasswordInput,
  Session,
  User,
  api,
  date,
  useRemote,
} from "./app-shared";
export function SecurityPage({
  user,
  onUser,
  notify,
  onLogout,
  emailChange,
}: {
  user: User;
  onUser: (u: User) => void;
  notify: (s: string) => void;
  onLogout: (info?: string) => void;
  emailChange: ReactNode;
}) {
  const [name, setName] = useState(user.name),
    [current, setCurrent] = useState(""),
    [password, setPassword] = useState(""),
    [confirm, setConfirm] = useState(""),
    [error, setError] = useState(""),
    [busy, setBusy] = useState(""),
    [all, setAll] = useState(false);
  const sessions = useRemote<{ items: Session[] }>("/sessions");
  return (
    <>
      <PageHeading title="账户安全" />
      <Notice text={error} />
      <Masonry>
        <TwoFactorAccount />
        <AutoRenewal />
        <TelegramAccount />
        <section className="card settings-card">
          <div className="section-title">
            <UserRound size={20} />
            <div>
              <h2>个人资料</h2>
            </div>
          </div>
          <div className="profile-summary">
            <Avatar user={user} large />
            <div>
              <h3>{user.name}</h3>
              <p>{user.email}</p>
              <Badge tone={user.role === "admin" ? "blue" : "neutral"}>
                {user.role === "admin"
                  ? "管理员"
                  : user.role === "support"
                    ? "客服"
                    : "普通用户"}
              </Badge>
            </div>
          </div>
          <form
            className="stack-form"
            onSubmit={async (e) => {
              e.preventDefault();
              setBusy("profile");
              setError("");
              try {
                const u = await api<User>("/profile", "PATCH", { name });
                onUser(u);
                notify("个人资料已更新");
              } catch (e) {
                setError((e as Error).message);
              } finally {
                setBusy("");
              }
            }}
          >
            <Field label="昵称">
              <input
                required
                minLength={2}
                maxLength={32}
                value={name}
                onChange={(e) => setName(e.target.value)}
              />
            </Field>
            <Field label="邮箱地址">
              <input value={user.email} disabled />
            </Field>
            <button className="primary align-end" disabled={!!busy}>
              {busy === "profile" ? "正在保存…" : "保存资料"}
            </button>
          </form>
        </section>
        <section className="card settings-card">
          <div className="section-title">
            <KeyRound size={20} />
            <div>
              <h2>修改密码</h2>
              <p>修改后所有设备都需要重新登录</p>
            </div>
          </div>
          <form
            className="stack-form"
            onSubmit={async (e) => {
              e.preventDefault();
              setError("");
              if (password !== confirm) {
                setError("两次输入的新密码不一致");
                return;
              }
              setBusy("password");
              try {
                await api("/password", "POST", { current, password });
                onLogout("密码已修改，请使用新密码登录");
              } catch (e) {
                setError((e as Error).message);
              } finally {
                setBusy("");
              }
            }}
          >
            <Field label="当前密码">
              <PasswordInput
                value={current}
                onChange={setCurrent}
                label="当前密码"
              />
            </Field>
            <Field label="新密码" hint="至少 12 位字符。">
              <PasswordInput
                value={password}
                onChange={setPassword}
                label="新密码"
                auto="new-password"
              />
            </Field>
            <Field label="确认新密码">
              <PasswordInput
                value={confirm}
                onChange={setConfirm}
                label="确认新密码"
                auto="new-password"
              />
            </Field>
            <button className="primary align-end" disabled={!!busy}>
              {busy === "password" ? "正在修改…" : "更新密码"}
            </button>
          </form>
        </section>
        <section className="card sessions-card">
          <div className="card-heading">
            <div>
              <h2>登录会话</h2>
              <p>最近授权的浏览器会话，不代表实时在线设备数量</p>
            </div>
            <button
              className="secondary danger-text"
              onClick={() => setAll(true)}
            >
              退出全部会话
            </button>
          </div>
          <Notice text={sessions.error} />
          {!sessions.data ? (
            <Loading />
          ) : (
            sessions.data.items.map((s) => (
              <div className="session-row" key={s.id}>
                <span className="session-icon">
                  <Monitor size={22} />
                </span>
                <div className="session-copy">
                  <b>
                    {s.user_agent.includes("Android")
                      ? "Android 浏览器"
                      : s.user_agent.includes("iPhone")
                        ? "iPhone 浏览器"
                        : s.user_agent.includes("Chrome")
                          ? "Chrome 浏览器"
                          : s.user_agent.includes("Firefox")
                            ? "Firefox 浏览器"
                            : "浏览器会话"}{" "}
                    {s.current && <Badge>当前会话</Badge>}
                  </b>
                  <p>
                    {s.ip} · {date(s.created_at)} 登录 · {date(s.expires_at)}{" "}
                    到期
                  </p>
                </div>
                <button
                  className="text-button danger-text"
                  disabled={!!busy}
                  onClick={async () => {
                    setBusy(s.id);
                    try {
                      await api(`/sessions/${s.id}`, "DELETE");
                      if (s.current) onLogout("当前会话已退出");
                      else {
                        sessions.refresh();
                        notify("会话已撤销");
                      }
                    } catch (e) {
                      setError((e as Error).message);
                    } finally {
                      setBusy("");
                    }
                  }}
                >
                  退出
                </button>
              </div>
            ))
          )}
        </section>
        {emailChange}
      </Masonry>
      {all && (
        <Dialog title="退出全部登录会话" close={() => setAll(false)}>
          <p className="dialog-description">
            包括当前浏览器在内的所有会话都会失效，需要重新登录。
          </p>
          <div className="dialog-actions">
            <button className="secondary" onClick={() => setAll(false)}>
              取消
            </button>
            <button
              className="danger-button"
              disabled={!!busy}
              onClick={async () => {
                setBusy("all");
                try {
                  await api("/sessions/revoke-all", "POST", {});
                  onLogout("全部登录会话已退出");
                } catch (e) {
                  setError((e as Error).message);
                  setAll(false);
                } finally {
                  setBusy("");
                }
              }}
            >
              确认退出全部
            </button>
          </div>
        </Dialog>
      )}
    </>
  );
}
