import { ImagePlus, Smile, X } from "lucide-react";
import { useEffect, useId, useRef, useState, type ReactNode } from "react";

const emoji = [
  ["👍", "赞同"],
  ["🙏", "感谢"],
  ["😊", "微笑"],
  ["👋", "打招呼"],
  ["✅", "已解决"],
  ["🎉", "庆祝"],
  ["🤔", "疑问"],
  ["😥", "担心"],
];

async function readPicture(file: File) {
  if (!file.size || file.size > 2 * 1024 * 1024)
    throw Error("请选择大小不超过 2 MiB 的图片。");
  const header = new Uint8Array(await file.slice(0, 12).arrayBuffer());
  const starts = (...bytes: number[]) => bytes.every((b, i) => header[i] === b);
  let mime: string;
  if (starts(137, 80, 78, 71, 13, 10, 26, 10)) mime = "image/png";
  else if (starts(255, 216, 255)) mime = "image/jpeg";
  else if (
    starts(82, 73, 70, 70) &&
    String.fromCharCode(...header.slice(8)) === "WEBP"
  )
    mime = "image/webp";
  else throw Error("请选择 PNG、JPEG 或 WebP 图片。");
  const url = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as string);
    reader.onerror = () => reject(Error("图片读取失败，请重新选择。"));
    reader.readAsDataURL(file.slice(0, file.size, mime));
  });
  const picture = new Image();
  await new Promise<void>((resolve, reject) => {
    picture.onload = () => resolve();
    picture.onerror = () => reject(Error("图片损坏或格式无法识别。"));
    picture.src = url;
  });
  const { naturalWidth: width, naturalHeight: height } = picture;
  if (Math.max(width, height) > 6000 || width * height > 12_000_000)
    throw Error("图片最长边须在 6000 像素内，且不得超过 1200 万像素。");
  return url;
}

export function TicketReplyForm({
  creating,
  busy,
  send,
  children,
}: {
  creating: boolean;
  busy: boolean;
  send: (
    body: string,
    image: string | undefined,
    close: boolean,
  ) => Promise<boolean>;
  children?: ReactNode;
}) {
  const [body, setBody] = useState("");
  const [file, setFile] = useState<File | null>(null);
  const [preview, setPreview] = useState("");
  const [error, setError] = useState("");
  const [showEmoji, setShowEmoji] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const text = useRef<HTMLTextAreaElement>(null);
  const emojiId = useId();
  const pending = !!file && !preview;

  useEffect(() => {
    if (!file) return;
    let active = true;
    readPicture(file)
      .then((url) => {
        if (active) setPreview(url);
      })
      .catch((e: Error) => {
        if (active) {
          setFile(null);
          setError(e.message);
        }
      });
    return () => {
      active = false;
    };
  }, [file]);

  function select(file: File | null) {
    setPreview("");
    setFile(file);
    setError("");
  }

  async function submit(close: boolean) {
    if (busy || pending) return;
    if (new TextEncoder().encode(body).length > 8000) {
      setError("工单内容最多 8000 字节，请缩短后再发送。");
      return;
    }
    if (!close && !body.trim() && !preview) {
      setError("请填写工单内容或添加图片。");
      return;
    }
    setError("");
    if (
      await send(
        body,
        preview ? preview.slice(preview.indexOf(",") + 1) : undefined,
        close,
      )
    ) {
      setBody("");
      select(null);
      setShowEmoji(false);
    }
  }

  function insertEmoji(value: string) {
    const field = text.current;
    if (!field) return;
    const start = field.selectionStart,
      end = field.selectionEnd;
    setBody(body.slice(0, start) + value + body.slice(end));
    setShowEmoji(false);
    requestAnimationFrame(() => {
      field.focus();
      field.setSelectionRange(start + value.length, start + value.length);
    });
  }

  return (
    <form
      className="stack-form"
      onSubmit={(event) => {
        event.preventDefault();
        void submit(false);
      }}
    >
      {children}
      <label className="field">
        <span>工单内容</span>
        <textarea
          ref={text}
          rows={4}
          value={body}
          maxLength={8000}
          disabled={busy}
          onChange={(event) => setBody(event.target.value)}
          onPaste={(event) => {
            const files = Array.from(event.clipboardData.files);
            if (!files.length) return;
            event.preventDefault();
            if (files.length > 1) setError("每条消息可添加一张图片。");
            else select(files[0]);
          }}
        />
      </label>
      <div className="ticket-editor-tools">
        <button
          type="button"
          className="secondary"
          disabled={busy}
          onClick={() => input.current?.click()}
        >
          <ImagePlus size={16} aria-hidden />
          {file ? "更换图片" : "添加图片"}
        </button>
        <input
          ref={input}
          type="file"
          hidden
          accept="image/png,image/jpeg,image/webp"
          aria-label="选择工单图片"
          disabled={busy}
          onChange={(event) => {
            const next = event.target.files?.[0];
            if (next) select(next);
            event.target.value = "";
          }}
        />
        <button
          type="button"
          className="secondary"
          disabled={busy}
          aria-expanded={showEmoji}
          aria-controls={emojiId}
          onClick={() => setShowEmoji(!showEmoji)}
        >
          <Smile size={16} aria-hidden />
          表情
        </button>
      </div>
      {showEmoji && (
        <div
          id={emojiId}
          className="ticket-emoji"
          role="group"
          aria-label="选择表情"
        >
          {emoji.map(([value, label]) => (
            <button
              key={value}
              type="button"
              className="secondary"
              aria-label={label}
              title={label}
              disabled={busy}
              onClick={() => insertEmoji(value)}
            >
              {value}
            </button>
          ))}
        </div>
      )}
      <small className="muted">
        可粘贴截图。每条限一张 PNG、JPEG 或静态 WebP 图片，最大 2 MiB。
      </small>
      {file && (
        <div className="ticket-image-draft">
          {preview ? (
            <img src={preview} alt="待发送图片预览" />
          ) : (
            <span role="status">正在读取图片…</span>
          )}
          <button
            type="button"
            className="secondary"
            disabled={busy}
            onClick={() => select(null)}
          >
            <X size={16} aria-hidden />
            移除图片
          </button>
        </div>
      )}
      {error && (
        <div className="error-note" role="alert">
          {error}
        </div>
      )}
      <div className="row-actions">
        <button type="submit" className="primary" disabled={busy || pending}>
          发送{creating ? "工单" : "回复"}
        </button>
        {!creating && (
          <button
            type="button"
            className="secondary"
            disabled={busy || pending}
            onClick={() => void submit(true)}
          >
            关闭工单
          </button>
        )}
      </div>
    </form>
  );
}

export function TicketMessageContent({
  body,
  hasImage,
  ticketId,
  messageId,
}: {
  body: string;
  hasImage?: boolean;
  ticketId: number;
  messageId: number;
}) {
  const src = `/api/tickets/${ticketId}/images/${messageId}`;
  return (
    <>
      {body && <p>{body}</p>}
      {hasImage && (
        <a
          className="ticket-message-image"
          href={src}
          target="_blank"
          rel="noopener noreferrer"
          aria-label="在新标签页查看工单图片"
        >
          <img src={src} loading="lazy" decoding="async" alt="工单图片" />
        </a>
      )}
    </>
  );
}
