import { useState } from "react";
import { ShieldCheck } from "lucide-react";
import { api, Auth, Field, Notice, useRemote } from "./app-shared";

export type FactorChallenge = {
  two_factor_required: true;
  challenge: string;
  expires_in: number;
};
export function SecondFactorLogin({
  challenge,
  done,
  back,
}: {
  challenge: string;
  done: (a: Auth) => void;
  back: () => void;
}) {
  const [code, setCode] = useState("");
  const [backup, setBackup] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  return (
    <form
      className="auth-form"
      onSubmit={async (e) => {
        e.preventDefault();
        setBusy(true);
        setError("");
        try {
          done(
            await api<Auth>("/login/two-factor", "POST", {
              challenge,
              code: code.trim(),
            }),
          );
        } catch (e) {
          setError((e as Error).message);
          setCode("");
        } finally {
          setBusy(false);
        }
      }}
    >
      <h3>二步验证</h3>
      <Notice text={error} />
      <Field label={backup ? "备用验证码" : "验证器验证码"}>
        <input
          autoFocus
          required
          autoComplete="one-time-code"
          inputMode={backup ? "text" : "numeric"}
          maxLength={backup ? 35 : 6}
          pattern={backup ? "[0-9A-Fa-f-]{32,35}" : "[0-9]{6}"}
          value={code}
          onChange={(e) => setCode(e.target.value)}
          aria-label={backup ? "备用验证码" : "验证器验证码"}
        />
      </Field>
      <button className="primary wide" disabled={busy}>
        {busy ? "验证中…" : "验证并登录"}
      </button>
      <button
        type="button"
        className="text-button"
        disabled={busy}
        onClick={() => {
          setBackup(!backup);
          setCode("");
          setError("");
        }}
      >
        {backup ? "使用验证器" : "使用备用验证码"}
      </button>
      <button
        type="button"
        className="text-button"
        disabled={busy}
        onClick={back}
      >
        返回登录
      </button>
    </form>
  );
}

export function TwoFactorAccount() {
  const state = useRemote<{ enabled: boolean; backup_remaining: number }>(
    "/two-factor",
  );
  const [action, setAction] = useState<"" | "setup" | "disable" | "backups">(
    "",
  );
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [setup, setSetup] = useState<{ secret: string; qr: string } | null>(
    null,
  );
  const [codes, setCodes] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  function clear() {
    setAction("");
    setPassword("");
    setCode("");
    setSetup(null);
    setError("");
  }
  function download() {
    const url = URL.createObjectURL(
      new Blob(
        [
          "二步验证备用码（每个仅可使用一次，请离线妥善保存）\n\n" +
            codes.join("\n"),
        ],
        { type: "text/plain;charset=utf-8" },
      ),
    );
    const a = document.createElement("a");
    a.href = url;
    a.download = "二步验证备用码.txt";
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }
  return (
    <section className="card settings-card two-factor-card">
      <div className="section-title">
        <ShieldCheck size={20} />
        <h2>二步验证</h2>
      </div>
      <Notice text={error || state.error} />
      {state.data && (
        <p>
          {state.data.enabled
            ? `已启用 · 剩余 ${state.data.backup_remaining} 个备用码`
            : "未启用"}
        </p>
      )}
      {!!codes.length ? (
        <div className="stack-form">
          <p>备用码仅显示这一次，每个可使用一次。</p>
          <pre className="two-factor-codes">{codes.join("\n")}</pre>
          <button className="secondary" onClick={download}>
            下载备用码
          </button>
          <button className="primary" onClick={() => setCodes([])}>
            我已妥善保存
          </button>
        </div>
      ) : action ? (
        <form
          className="stack-form"
          onSubmit={async (e) => {
            e.preventDefault();
            setBusy(true);
            setError("");
            try {
              if (action === "setup" && !setup) {
                setSetup(await api("/two-factor/setup", "POST", { password }));
                setPassword("");
              } else {
                const v = await api<{ backup_codes?: string[] }>(
                  "/two-factor/" + (action === "setup" ? "enable" : action),
                  "POST",
                  action === "setup" ? { code } : { password, code },
                );
                clear();
                setCodes(v.backup_codes || []);
                state.refresh();
              }
            } catch (e) {
              setError((e as Error).message);
            } finally {
              setBusy(false);
            }
          }}
        >
          {setup ? (
            <>
              <img
                className="two-factor-qr"
                src={setup.qr}
                alt="验证器绑定二维码"
              />
              <Field label="手动输入密钥">
                <input readOnly value={setup.secret} />
              </Field>
              <p className="muted">
                使用验证器扫描二维码，再输入当前验证码完成绑定。
              </p>
            </>
          ) : (
            <Field label="当前登录密码">
              <input
                type="password"
                autoComplete="current-password"
                required
                maxLength={128}
                value={password}
                onChange={(e) => setPassword(e.target.value)}
              />
            </Field>
          )}
          {(setup || action !== "setup") && (
            <Field label={setup ? "验证器验证码" : "验证器验证码或备用码"}>
              <input
                required
                autoComplete="one-time-code"
                maxLength={35}
                value={code}
                onChange={(e) => setCode(e.target.value)}
              />
            </Field>
          )}
          <button className="primary" disabled={busy}>
            {busy
              ? "处理中…"
              : action === "setup"
                ? setup
                  ? "确认启用"
                  : "生成绑定二维码"
                : action === "disable"
                  ? "确认关闭二步验证"
                  : "重新生成备用码"}
          </button>
          <button
            type="button"
            className="secondary"
            disabled={busy}
            onClick={clear}
          >
            取消
          </button>
        </form>
      ) : (
        state.data && (
          <div className="button-row">
            {state.data.enabled ? (
              <>
                <button
                  className="secondary"
                  onClick={() => setAction("backups")}
                >
                  重新生成备用码
                </button>
                <button
                  className="secondary danger-text"
                  onClick={() => setAction("disable")}
                >
                  关闭二步验证
                </button>
              </>
            ) : (
              <button className="primary" onClick={() => setAction("setup")}>
                启用二步验证
              </button>
            )}
          </div>
        )
      )}
    </section>
  );
}
