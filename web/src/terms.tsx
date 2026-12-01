import { useData, Modal, Message } from "./network";
type Terms = {
  title: string;
  merchant: string;
  sections: { title: string; body: string }[];
};
export function TermsContent() {
  const { data, error } = useData<Terms>("/terms");
  return (
    <div className="terms-content">
      <Message text={error} />
      {!data ? (
        <p>正在加载条款…</p>
      ) : (
        <>
          <h2>
            {data.merchant} · {data.title}
          </h2>
          {data.sections.map((s) => (
            <section key={s.title}>
              <h3>{s.title}</h3>
              <p>{s.body}</p>
            </section>
          ))}
        </>
      )}
    </div>
  );
}
export function TermsDialog({
  url,
  close,
}: {
  url?: string;
  close: () => void;
}) {
  const external =
    !!url && url !== "/terms" && url !== location.origin + "/terms";
  return (
    <Modal title="站点服务条款" close={close}>
      {external ? (
        <div className="terms-content">
          <p>
            <a href={url} target="_blank" rel="noopener noreferrer">
              在新窗口阅读服务条款
            </a>
          </p>
          <iframe
            title="站点服务条款内容"
            className="terms-frame"
            src={url}
            sandbox=""
            referrerPolicy="no-referrer"
          />
          <p className="muted">如页面不允许嵌入，请使用上方链接阅读。</p>
        </div>
      ) : (
        <TermsContent />
      )}
    </Modal>
  );
}
