import { useEffect, useState } from "react";
import { LayoutDashboard, Mail, Users } from "lucide-react";
import { Shell, navigate, type User, type Public } from "../app-shared";
import {
  Heading,
  Message,
  Modal,
  ListPager,
  bytes,
  stamp,
  useData,
  useUserSearch,
} from "../network";
import { TicketsPage, money } from "../operations";
import { usePageSize } from "../pagination";
type Row = Record<string, any>;
const nav = [
  { path: "/support", name: "客服工作台", icon: LayoutDashboard },
  { path: "/support/tickets", name: "工单处理", icon: Mail },
  { path: "/support/users", name: "用户查询", icon: Users },
];
function Overview() {
  const data = useData<Row>("/support/overview", true);
  return (
    <>
      <Heading title="客服工作台" />
      <Message text={data.error} />
      <div className="metric-grid support-metrics">
        {[
          ["待回复工单", "pending"],
          ["已回复工单", "answered"],
          ["已关闭工单", "closed"],
        ].map(([label, key]) => (
          <section className="card metric-card" key={key}>
            <h3>{label}</h3>
            <strong>{data.data?.[key] ?? "—"}</strong>
          </section>
        ))}
      </div>
      <section className="card">
        <button
          className="primary"
          onClick={() => navigate("/support/tickets")}
        >
          处理工单
        </button>
      </section>
    </>
  );
}
function Detail({ id, close }: { id: number; close: () => void }) {
  const data = useData<Row>("/support/users/" + id),
    u = data.data?.user,
    g = u?.grant;
  return (
    <Modal title="用户资料" close={close}>
      <Message text={data.error} />
      {!u && !data.error && <p>正在加载…</p>}
      {u && (
        <>
          <div className="support-facts">
            <div>
              <span>用户名</span>
              <b>{u.name}</b>
            </div>
            <div>
              <span>邮箱</span>
              <b>{u.email}</b>
            </div>
            <div>
              <span>账户状态</span>
              <b>
                {u.enabled ? "已启用" : "已停用"}
                {u.subscription_frozen ? " · 订阅已冻结" : ""}
              </b>
            </div>
            <div>
              <span>套餐</span>
              <b>{g?.plan_name || "无套餐"}</b>
            </div>
            <div>
              <span>已用 / 总流量</span>
              <b>
                {g
                  ? `${bytes(g.upload + g.download)} / ${g.metered_rate ? "按流量计费" : bytes(g.quota_bytes)}`
                  : "—"}
              </b>
            </div>
            <div>
              <span>到期时间</span>
              <b>
                {g?.one_time ? "无到期时间" : g ? stamp(g.expires_at) : "—"}
              </b>
            </div>
          </div>
          <h3>最近 20 笔订单</h3>
          <div className="table-scroll">
            <table>
              <thead>
                <tr>
                  <th>订单号</th>
                  <th>套餐</th>
                  <th>金额</th>
                  <th>状态</th>
                  <th>创建时间</th>
                </tr>
              </thead>
              <tbody>
                {data.data?.orders.map((o: Row) => (
                  <tr key={o.id}>
                    <td>{o.number}</td>
                    <td>{o.plan_name}</td>
                    <td>{money(o.amount_cents + o.fee_cents)}</td>
                    <td>
                      {{
                        paid: "已支付",
                        pending: "待支付",
                        cancelled: "已取消",
                      }[o.status as string] || o.status}
                    </td>
                    <td>{stamp(o.created_at)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          {!data.data?.orders.length && <p className="muted">暂无订单</p>}
        </>
      )}
    </Modal>
  );
}
function UsersPage() {
  const [input, setInput] = useState(""),
    [search, setSearch] = useState(""),
    [page, setPage] = useState(1),
    [id, setId] = useState<number | null>(null);
  const [size, setSize] = usePageSize("support-users");
  const data = useUserSearch<Row>(
    "support", search, `?page=${page}&page_size=${size}`,
  );
  return (
    <>
      <Heading title="用户查询" />
      <Message text={data.error} />
      <section className="card">
        <form
          className="support-search"
          onSubmit={(e) => {
            e.preventDefault();
            setSearch(input.trim());
            setPage(1);
          }}
        >
          <input
            aria-label="搜索用户名、邮箱或订阅链接"
            placeholder="用户名、邮箱或订阅链接"
            maxLength={2048}
            autoComplete="off"
            spellCheck={false}
            value={input}
            onChange={(e) => setInput(e.target.value)}
          />
          <button className="primary">搜索</button>
        </form>
        <div className="table-scroll">
          <table>
            <thead>
              <tr>
                <th>用户</th>
                <th>账户状态</th>
                <th>注册时间</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              {data.data?.items.map((u: Row) => (
                <tr key={u.id}>
                  <td>
                    <div className="cell-lines">
                      <b>{u.name}</b>
                      <small>{u.email}</small>
                    </div>
                  </td>
                  <td>
                    <span className={"badge " + (u.enabled ? "green" : "red")}>
                      {u.enabled ? "已启用" : "已停用"}
                    </span>
                    {u.subscription_frozen && (
                      <span className="badge red">订阅已冻结</span>
                    )}
                  </td>
                  <td>{stamp(u.created_at)}</td>
                  <td>
                    <button className="text-button" onClick={() => setId(u.id)}>
                      查看
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        {data.data && !data.data.items.length && (
          <div className="empty">未找到用户</div>
        )}
        <ListPager
          page={data.data?.page ?? page}
          total={data.data?.total ?? 0}
          change={setPage}
          size={size}
          onSize={(n) => {
            setSize(n);
            setPage(1);
          }}
        />
      </section>
      {id !== null && <Detail key={id} id={id} close={() => setId(null)} />}
    </>
  );
}
export default function SupportScreen({
  user,
  site,
  path,
  logout,
}: {
  user: User;
  site: Public;
  path: string;
  logout: () => void;
}) {
  useEffect(() => {
    if (!nav.some((n) => n.path === path)) navigate("/support");
  }, [path]);
  return (
    <Shell user={user} site={site} path={path} logout={logout} nav={nav}>
      {path === "/support/tickets" ? (
        <TicketsPage support />
      ) : path === "/support/users" ? (
        <UsersPage />
      ) : (
        <Overview />
      )}
    </Shell>
  );
}
