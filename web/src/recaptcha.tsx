import { useEffect, useRef, useState, type RefObject } from "react";

type GoogleApi = {
  render(element: HTMLElement, options: Record<string, unknown>): number;
  execute(id: number, options: { action: string }): Promise<string>;
  reset(id: number): void;
};

declare global {
  interface Window {
    grecaptcha?: GoogleApi;
    astrivaRecaptchaReady?: () => void;
  }
}

let loading: Promise<GoogleApi> | undefined;
function loadGoogle(): Promise<GoogleApi> {
  if (window.grecaptcha?.render) return Promise.resolve(window.grecaptcha);
  if (loading) return loading;
  loading = new Promise<GoogleApi>((resolve, reject) => {
    const script = document.createElement("script");
    const fail = () => {
      clearTimeout(timer);
      delete window.astrivaRecaptchaReady;
      script.remove();
      loading = undefined;
      reject(new Error("无法加载 Google 人机验证，请检查网络后重试。"));
    };
    const timer = window.setTimeout(fail, 15000);
    window.astrivaRecaptchaReady = () => {
      if (!window.grecaptcha?.render) return fail();
      clearTimeout(timer);
      delete window.astrivaRecaptchaReady;
      resolve(window.grecaptcha);
    };
    script.async = true;
    script.onerror = fail;
    script.src =
      "https://www.google.com/recaptcha/api.js?onload=astrivaRecaptchaReady&render=explicit";
    document.head.appendChild(script);
  });
  return loading;
}

export function Recaptcha({
  sitekey,
  scoreBased,
  action,
  execute,
  onToken,
}: {
  sitekey: string;
  scoreBased: boolean;
  action: string;
  execute: RefObject<(() => Promise<string>) | null>;
  onToken: (token: string) => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const host = useRef<HTMLDivElement>(null);
  const [compact, setCompact] = useState<boolean | null>(null);
  const [error, setError] = useState("");
  const [pending, setPending] = useState(true);
  const [attempt, retry] = useState(0);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const measure = () => setCompact(!scoreBased && el.clientWidth < 304);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [scoreBased]);

  useEffect(() => {
    const parent = host.current;
    if (compact === null || !parent) return;
    const element = document.createElement("div");
    parent.appendChild(element);
    let active = true;
    let id: number | undefined;
    setError("");
    setPending(true);
    onToken("");
    const failed = (message: string) => {
      if (!active) return;
      onToken("");
      setPending(false);
      setError(message);
    };
    loadGoogle()
      .then((api) => {
        if (!active) return;
        id = api.render(element, {
          sitekey,
          theme:
            document.documentElement.dataset.mode === "dark" ? "dark" : "light",
          size: scoreBased ? "invisible" : compact ? "compact" : "normal",
          ...(scoreBased ? { badge: "inline" } : {}),
          callback: (value: string) => {
            if (active) {
              setError("");
              onToken(value);
            }
          },
          "expired-callback": () => failed("验证已过期，请重新验证。"),
          "error-callback": () => failed("Google 人机验证失败，请重试。"),
        });
        const widget = id;
        if (scoreBased)
          execute.current = async () => {
            let timer: number | undefined;
            try {
              const value = await Promise.race([
                api.execute(widget, { action }),
                new Promise<never>((_, reject) => {
                  timer = window.setTimeout(() => reject(new Error()), 15000);
                }),
              ]);
              if (!value || !active) throw new Error();
              return value;
            } catch {
              throw new Error("Google 人机验证未完成，请稍后重试。");
            } finally {
              window.clearTimeout(timer);
            }
          };
        setPending(false);
      })
      .catch(() => failed("无法加载 Google 人机验证，请检查网络后重试。"));
    return () => {
      active = false;
      execute.current = null;
      onToken("");
      if (id !== undefined) window.grecaptcha?.reset(id);
      element.remove();
    };
  }, [sitekey, scoreBased, action, execute, onToken, compact, attempt]);

  return (
    <div className="turnstile-box" ref={box}>
      <div
        ref={host}
        className={scoreBased ? "recaptcha-invisible" : "recaptcha-checkbox"}
      />
      {scoreBased && (
        <small>
          本网站受 reCAPTCHA 保护，适用 Google{" "}
          <a
            href="https://policies.google.com/privacy"
            target="_blank"
            rel="noreferrer"
          >
            隐私权政策
          </a>
          和
          <a
            href="https://policies.google.com/terms"
            target="_blank"
            rel="noreferrer"
          >
            服务条款
          </a>
          。
        </small>
      )}
      {pending && (
        <p className="turnstile-status" role="status">
          正在加载安全验证…
        </p>
      )}
      {error && (
        <>
          <p className="error-note" role="alert">
            {error}
          </p>
          <button
            type="button"
            className="secondary"
            onClick={() => retry((v) => v + 1)}
          >
            重新验证
          </button>
        </>
      )}
    </div>
  );
}
