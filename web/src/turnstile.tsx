import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
declare global {
  interface Window {
    turnstile?: {
      render: (
        element: HTMLElement,
        options: Record<string, unknown>,
      ) => string;
      remove: (id: string) => void;
    };
  }
}
let script: Promise<void> | null = null;
function loadTurnstile(): Promise<void> {
  if (script) return script;
  if (window.turnstile) return Promise.resolve();
  script = new Promise<void>((resolve, reject) => {
    const element = document.createElement("script");
    const failed = () => {
      clearTimeout(timeout);
      element.remove();
      script = null;
      reject(new Error("无法加载 Cloudflare 验证，请检查网络后重试。"));
    };
    const timeout = window.setTimeout(failed, 20000);
    element.src =
      "https://challenges.cloudflare.com/turnstile/v0/api.js?render=explicit";
    element.async = true;
    element.onload = () => {
      if (!window.turnstile) {
        failed();
        return;
      }
      clearTimeout(timeout);
      resolve();
    };
    element.onerror = failed;
    document.head.appendChild(element);
  });
  return script;
}
function explain(code: string) {
  if (/^(300|600)/.test(code))
    return "Cloudflare 未通过本次安全检查，请使用常用浏览器重新验证。";
  if (code === "110200")
    return "当前域名未获 Cloudflare 验证授权，请管理员在验证码组件中添加本站域名。";
  if (["110100", "110110", "400020"].includes(code))
    return "验证码 Site Key 无效，请管理员检查组件配置。";
  if (code === "200500")
    return "无法加载验证窗口，请检查 challenges.cloudflare.com 是否可访问后重试。";
  if (["110600", "110620"].includes(code)) return "验证已超时，请重新验证。";
  if (code === "200100")
    return "验证时间或缓存异常，请检查设备时间并刷新页面。";
  return "验证未完成，请重试；若持续失败，请更换网络或浏览器。";
}
export function Turnstile({
  sitekey,
  action,
  onToken,
}: {
  sitekey: string;
  action: string;
  onToken: (v: string) => void;
}) {
  const container = useRef<HTMLDivElement>(null),
    ref = useRef<HTMLDivElement>(null),
    callback = useRef(onToken);
  const [error, setError] = useState(""),
    [loading, setLoading] = useState(true),
    [attempt, retry] = useState(0);
  const [mode, setMode] = useState(
    document.documentElement.dataset.mode === "dark" ? "dark" : "light",
  );
  const [compact, setCompact] = useState<boolean | null>(null);
  callback.current = onToken;
  useLayoutEffect(() => {
    const observer = new MutationObserver(() =>
      setMode(
        document.documentElement.dataset.mode === "dark" ? "dark" : "light",
      ),
    );
    observer.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["data-mode"],
    });
    const size = new ResizeObserver(([entry]) =>
      setCompact(entry.contentRect.width < 300),
    );
    if (container.current) {
      setCompact(container.current.getBoundingClientRect().width < 300);
      size.observe(container.current);
    }
    return () => {
      observer.disconnect();
      size.disconnect();
    };
  }, []);
  useEffect(() => {
    if (compact === null) return;
    let alive = true,
      id: string | undefined;
    callback.current("");
    setError("");
    setLoading(true);
    loadTurnstile()
      .then(() => {
        if (!alive || !ref.current || !window.turnstile) return;
        id = window.turnstile.render(ref.current, {
          sitekey,
          action,
          theme: mode,
          size: compact ? "compact" : "flexible",
          "response-field": false,
          "unsupported-callback": () => {
            if (alive) {
              callback.current("");
              setError(
                "当前浏览器不支持安全验证，请使用新版 Safari、Chrome 或 Firefox 打开本站。",
              );
              setLoading(false);
            }
          },
          "refresh-expired": "auto",
          "before-interactive-callback": () => {
            if (alive) setLoading(false);
          },
          callback: (token: string) => {
            if (alive) {
              callback.current(token);
              setError("");
              setLoading(false);
            }
          },
          "expired-callback": () => {
            if (alive) {
              callback.current("");
              setError("验证已过期，请重新验证。");
            }
          },
          "timeout-callback": () => {
            if (alive) {
              callback.current("");
              setError("验证超时，请重试。");
              setLoading(false);
            }
          },
          "error-callback": (code: string) => {
            if (alive) {
              callback.current("");
              setError(explain(code) + "（" + code + "）");
              setLoading(false);
            }
          },
        });
      })
      .catch((e) => {
        if (alive) {
          setError(e.message);
          setLoading(false);
        }
      });
    return () => {
      alive = false;
      if (id) window.turnstile?.remove(id);
    };
  }, [sitekey, action, attempt, mode, compact]);
  return (
    <div ref={container} className="turnstile-box">
      <div
        ref={ref}
        className={"turnstile-widget" + (compact ? " is-compact" : "")}
      />
      {loading && (
        <p className="turnstile-status" role="status">
          正在加载安全验证…
        </p>
      )}
      {error && (
        <>
          <p role="alert" className="error-note">
            {error}
          </p>
          <button
            type="button"
            className="secondary"
            onClick={() => retry((n) => n + 1)}
          >
            重新验证
          </button>
        </>
      )}
    </div>
  );
}
