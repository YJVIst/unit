import { useEffect, useState } from "react";
type Row = Record<string, any>;
const STORE = "astriva-maintenance-job";
function watch(job: Row) {
  sessionStorage.setItem(STORE, JSON.stringify(job));
  window.dispatchEvent(new Event("maintenance-job"));
}
export function MaintenanceMonitor() {
  const [job, J] = useState<Row | null>(() => {
      try {
        return JSON.parse(sessionStorage.getItem(STORE) || "null");
      } catch {
        return null;
      }
    }),
    [offline, O] = useState(false);
  useEffect(() => {
    const update = () => {
      try {
        J(JSON.parse(sessionStorage.getItem(STORE) || "null"));
      } catch {}
    };
    window.addEventListener("maintenance-job", update);
    return () => window.removeEventListener("maintenance-job", update);
  }, []);
  useEffect(() => {
    if (!job || job.state !== "running") return;
    let alive = true,
      running = false;
    const poll = async () => {
      if (running) return;
      running = true;
      try {
        const r = await fetch("/api/maintenance/progress/" + job.id, {
          headers: { "X-Maintenance-Key": job.monitor_key },
          cache: "no-store",
          signal: AbortSignal.timeout(10000),
        });
        if (!r.ok) throw Error();
        const v = await r.json();
        if (alive) {
          const next = { ...v, monitor_key: job.monitor_key };
          J(next);
          O(false);
          sessionStorage.setItem(STORE, JSON.stringify(next));
        }
      } catch {
        if (alive) O(true);
      } finally {
        running = false;
      }
    };
    void poll();
    const timer = setInterval(poll, 3000);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [job?.id, job?.state]);
  if (!job) return null;
  return (
    <aside
      className={
        "maintenance-banner " + (job.state === "failed" ? "failed" : "")
      }
      role="status"
    >
      <div>
        <strong>
          {job.state === "running"
            ? "维护任务进行中"
            : job.state === "succeeded"
              ? "维护任务已完成"
              : "维护任务未完成"}
        </strong>
        <p>
          {offline
            ? "主控暂时无法连接，维护服务仍独立运行，正在等待恢复…"
            : job.error || job.phase}
        </p>
        {job.state === "succeeded" && job.kind === "restore" && (
          <p>请使用备份中的管理员账户重新登录。</p>
        )}
      </div>
      {job.state === "running" ? (
        <progress max={100} value={job.progress || 0} />
      ) : (
        <button
          className="secondary"
          onClick={() => {
            sessionStorage.removeItem(STORE);
            J(null);
            location.reload();
          }}
        >
          刷新页面
        </button>
      )}
    </aside>
  );
}
