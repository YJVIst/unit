import { useCallback, useEffect, useId, useRef, useState } from "react";
export type ImageProof = { id: string; answer: string };
type Challenge = { id: string; image: string; expires_in: number };
export function ImageCaptcha({
  action,
  onProof,
}: {
  action: string;
  onProof: (proof: ImageProof) => void;
}) {
  const [challenge, setChallenge] = useState<Challenge | null>(null);
  const [answer, setAnswer] = useState("");
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  const current = useRef<Challenge | null>(null);
  const pending = useRef<AbortController | null>(null);
  const inputId = useId();
  const load = useCallback(async () => {
    pending.current?.abort();
    const controller = new AbortController();
    pending.current = controller;
    setLoading(true);
    setAnswer("");
    setError("");
    onProof({ id: "", answer: "" });
    const query = new URLSearchParams({ action });
    if (current.current) query.set("previous", current.current.id);
    try {
      const response = await fetch("/api/captcha/image?" + query, {
        credentials: "same-origin",
        cache: "no-store",
        signal: controller.signal,
      });
      const data = await response.json();
      if (!response.ok) throw Error(data.error || "图形验证码加载失败，请重试");
      if (controller.signal.aborted) return;
      current.current = data;
      setChallenge(data);
    } catch (e) {
      if (!controller.signal.aborted) {
        setChallenge(null);
        setError((e as Error).message);
      }
    } finally {
      if (!controller.signal.aborted) setLoading(false);
    }
  }, [action, onProof]);
  useEffect(() => {
    void load();
    return () => pending.current?.abort();
  }, [load]);
  useEffect(() => {
    if (!challenge) return;
    const timer = setTimeout(() => {
      setChallenge(null);
      setAnswer("");
      onProof({ id: "", answer: "" });
      setError("图形验证码已过期，请点击图片更换");
    }, challenge.expires_in * 1000);
    return () => clearTimeout(timer);
  }, [challenge, onProof]);
  return (
    <div className="field">
      <label htmlFor={inputId}>图形验证码</label>
      <div className="image-captcha-row">
        <input
          id={inputId}
          aria-label="图形验证码"
          inputMode="numeric"
          autoComplete="off"
          maxLength={6}
          placeholder="输入 6 位数字"
          value={answer}
          disabled={loading || !challenge}
          onChange={(e) => {
            const value = e.target.value.replace(/[^0-9]/g, "");
            setAnswer(value);
            onProof({ id: challenge?.id || "", answer: value });
          }}
        />
        <button
          type="button"
          className="image-captcha-refresh"
          aria-label="更换图形验证码"
          title="点击更换图形验证码"
          disabled={loading}
          onClick={() => void load()}
        >
          {loading ? (
            "正在加载…"
          ) : challenge ? (
            <img
              src={challenge.image}
              alt="图形验证码图片，点击更换"
              width={224}
              height={72}
            />
          ) : (
            "重新加载验证码"
          )}
        </button>
      </div>
      {error ? (
        <small role="alert" className="danger-text">
          {error}
        </small>
      ) : (
        <small>点击图片可更换验证码</small>
      )}
    </div>
  );
}
