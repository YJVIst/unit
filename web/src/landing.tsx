import { RichText } from "./rich-text";
import { useEffect, useState } from "react";
import {
  ArrowDown,
  ArrowRight,
  ArrowUpRight,
  Check,
  ChevronDown,
  Globe2,
  Layers3,
  Menu,
  MonitorSmartphone,
  Orbit,
  ShieldCheck,
  X,
} from "lucide-react";
import { useRemote } from "./app-shared";
import { cycles } from "./business";
import { bytes } from "./network";
import { money } from "./operations";
import { hongKongYear } from "./time";
import { SoftwareCredit } from "./software-credit";
import "./landing.css";

type Site = {
  site_name: string;
  registration_open: boolean;
  appearance?: { icon: string };
  tos_enabled?: boolean;
  tos_url?: string;
};

type PublicPlan = {
  id: number;
  name: string;
  description: string;
  metered_rate?: number;
  metered_min: number;
  renewals_paused: boolean;
  traffic_bytes: number;
  device_limit: number;
  prices: Record<string, number | undefined>;
};

function PlanCard({ plan }: { plan: PublicPlan }) {
  const offers = Object.entries(cycles).filter(
    ([cycle]) => cycle !== "reset" && plan.prices[cycle] != null,
  );
  return (
    <article className="landing-plan">
      <h3>{plan.name}</h3>
      <p className="landing-plan-limits">
        {plan.metered_rate ? "按流量计费" : bytes(plan.traffic_bytes) + " 流量"}{" "}
        ·{" "}
        {plan.device_limit
          ? `${plan.device_limit} 个在线出口 IP`
          : "不限在线出口 IP"}
      </p>
      {plan.description && (
        <RichText className="landing-plan-description" source={plan.description} />
      )}
      {plan.renewals_paused && <small>已暂停续费</small>}
      <div className="landing-plan-pricing">
        {plan.metered_rate ? (
          <dl>
            <div>
              <dt>每 GB</dt>
              <dd>{money(plan.metered_rate)}</dd>
            </div>
            <div>
              <dt>最低开通余额</dt>
              <dd>{money(plan.metered_min)}</dd>
            </div>
          </dl>
        ) : offers.length ? (
          <dl>
            {offers.map(([cycle, label]) => (
              <div key={cycle}>
                <dt>{label}</dt>
                <dd>{money(plan.prices[cycle]!)}</dd>
              </div>
            ))}
          </dl>
        ) : (
          <p>暂未开放新购</p>
        )}
        {plan.prices.reset != null && (
          <dl className="landing-plan-reset">
            <div>
              <dt>重置流量（每次）</dt>
              <dd>{money(plan.prices.reset)}</dd>
            </div>
          </dl>
        )}
      </div>
    </article>
  );
}

function OrbitalScene() {
  return (
    <div className="landing-scene" aria-hidden="true">
      <div className="landing-scene-halo" />
      <svg className="landing-orbit" viewBox="0 0 660 600" fill="none">
        <defs>
          <radialGradient id="landing-planet" cx=".28" cy=".2" r=".85">
            <stop stopColor="#b0a8ff" />
            <stop offset=".28" stopColor="#6463d2" />
            <stop offset=".65" stopColor="#282a68" />
            <stop offset="1" stopColor="#0b102c" />
          </radialGradient>
          <linearGradient
            id="landing-rim"
            x1="170"
            y1="130"
            x2="450"
            y2="440"
            gradientUnits="userSpaceOnUse"
          >
            <stop stopColor="#d4cdff" />
            <stop offset=".5" stopColor="#7d8fff" stopOpacity=".4" />
            <stop offset="1" stopColor="#9ebdff" stopOpacity="0" />
          </linearGradient>
          <linearGradient
            id="landing-ring"
            x1="50"
            y1="200"
            x2="580"
            y2="430"
            gradientUnits="userSpaceOnUse"
          >
            <stop stopColor="#68e0ec" stopOpacity=".05" />
            <stop offset=".35" stopColor="#82d7f4" />
            <stop offset=".7" stopColor="#b296ff" />
            <stop offset="1" stopColor="#e48acd" stopOpacity=".1" />
          </linearGradient>
          <clipPath id="landing-sphere-clip">
            <circle cx="330" cy="290" r="153" />
          </clipPath>
          <filter id="landing-glow">
            <feGaussianBlur stdDeviation="3" />
          </filter>
        </defs>
        <circle
          cx="330"
          cy="290"
          r="235"
          stroke="#9f9cde"
          strokeOpacity=".12"
          strokeDasharray="2 10"
        />
        <circle
          cx="330"
          cy="290"
          r="202"
          stroke="#9f9cde"
          strokeOpacity=".08"
        />
        <ellipse
          cx="330"
          cy="290"
          rx="286"
          ry="92"
          transform="rotate(-26 330 290)"
          stroke="url(#landing-ring)"
          strokeOpacity=".4"
        />
        <circle
          cx="330"
          cy="290"
          r="153"
          fill="url(#landing-planet)"
          stroke="url(#landing-rim)"
          strokeWidth="2"
        />
        <g
          clipPath="url(#landing-sphere-clip)"
          stroke="#d5d4ff"
          strokeOpacity=".15"
        >
          {[42, 90, 130].map((r) => (
            <ellipse
              key={r}
              cx="330"
              cy="290"
              rx={r}
              ry="153"
              transform="rotate(-20 330 290)"
            />
          ))}
          {[-96, -48, 0, 48, 96].map((y) => (
            <ellipse
              key={y}
              cx="330"
              cy={290 + y}
              rx={Math.sqrt(153 ** 2 - y ** 2)}
              ry="23"
              transform="rotate(-20 330 290)"
            />
          ))}
          <path d="M180 290H480M330 137V443" transform="rotate(-20 330 290)" />
        </g>
        <path
          d="M73 415C151 469 596 274 588 165"
          stroke="url(#landing-ring)"
          strokeWidth="6"
          filter="url(#landing-glow)"
          opacity=".55"
        />
        <path
          d="M73 415C151 469 596 274 588 165"
          stroke="url(#landing-ring)"
          strokeWidth="2"
        />
        <g className="landing-satellite">
          <circle cx="330" cy="55" r="5" fill="#d9e9ff" />
          <circle cx="330" cy="55" r="12" stroke="#adb7ff" strokeOpacity=".3" />
        </g>
        <circle cx="220" cy="224" r="3" fill="#e0ecff" />
        <circle cx="220" cy="224" r="10" stroke="#d9e9ff" strokeOpacity=".35" />
        <circle cx="391" cy="349" r="3" fill="#c3c7ff" />
        <path
          d="M220 224Q325 190 391 349"
          stroke="#c7d8ff"
          strokeDasharray="3 5"
          strokeOpacity=".55"
        />
        <path
          d="M85 87H117M101 71V103M553 460H573M563 450V470"
          stroke="#8e90b9"
          strokeOpacity=".5"
        />
      </svg>
      <div className="landing-float landing-float-top">
        <span>
          <Layers3 size={17} />
        </span>
        <div>
          <small>ONE SUBSCRIPTION</small>
          <strong>一个订阅，多端接入</strong>
        </div>
      </div>
      <div className="landing-float landing-float-bottom">
        <span>
          <Orbit size={18} />
        </span>
        <div>
          <small>YOUR OWN ORBIT</small>
          <strong>连接，自有节奏</strong>
        </div>
      </div>
      <div className="landing-scene-coordinate">
        01 / EXPLORE THE CONNECTION
      </div>
    </div>
  );
}

export function Landing({ site, signedIn }: { site: Site; signedIn: boolean }) {
  const [menu, setMenu] = useState(false);
  const catalog = useRemote<{ items: PublicPlan[] }>("/public/plans");
  const showPlans = !!catalog.data?.items.length || !!catalog.error;
  useEffect(() => {
    if (showPlans && window.location.hash === "#plans") {
      document.getElementById("plans")?.scrollIntoView();
    }
  }, [showPlans]);
  const destination = signedIn
    ? "/app"
    : site.registration_open
      ? "/register"
      : "/login";
  const action = signedIn
    ? "进入用户中心"
    : site.registration_open
      ? "开启你的连接"
      : "登录账户";
  const brand = (
    <>
      <img
        src={site.appearance?.icon || "/logo.svg"}
        alt=""
        width="32"
        height="32"
      />
      <span>{site.site_name}</span>
    </>
  );
  return (
    <div className="landing">
      <a className="landing-skip" href="#landing-content">
        跳至主要内容
      </a>
      <header className="landing-header">
        <div className="landing-nav-wrap">
          <a
            className="landing-brand"
            href="/"
            aria-label={`${site.site_name} 首页`}
          >
            {brand}
          </a>
          <nav
            className={`landing-nav${menu ? " is-open" : ""}`}
            id="landing-nav"
            aria-label="首页导航"
          >
            {showPlans && (
              <a href="#plans" onClick={() => setMenu(false)}>
                套餐与价格
              </a>
            )}
            <a href="#experience" onClick={() => setMenu(false)}>
              连接体验
            </a>
            <a href="#start" onClick={() => setMenu(false)}>
              快速开始
            </a>
            <a href="#questions" onClick={() => setMenu(false)}>
              常见问题
            </a>
          </nav>
          <div className="landing-nav-actions">
            <a
              className="landing-nav-login"
              href={signedIn ? "/app" : "/login"}
            >
              {signedIn ? "用户中心" : "登录"}
              <ArrowUpRight size={15} />
            </a>
            <button
              className="landing-menu"
              aria-label={menu ? "收起导航" : "展开导航"}
              aria-expanded={menu}
              aria-controls="landing-nav"
              onClick={() => setMenu(!menu)}
            >
              {menu ? <X size={21} /> : <Menu size={21} />}
            </button>
          </div>
        </div>
      </header>
      <main id="landing-content">
        <section
          className="landing-hero landing-wrap"
          aria-labelledby="landing-title"
        >
          <div className="landing-hero-copy">
            <div className="landing-eyebrow">
              <span /> YOUR NEXT CONNECTION
            </div>
            <h1 id="landing-title">
              世界很大。
              <br />
              <span>让连接发生。</span>
            </h1>
            <p className="landing-lead">
              从一份订阅出发，连接你的数字日常。
              <br className="landing-desktop-break" />
              账户、套餐与设备，在这里轻松掌握。
            </p>
            <div className="landing-hero-actions">
              <a
                className="landing-button landing-button-primary"
                href={destination}
              >
                {action}
                <ArrowRight size={19} />
              </a>
              <a
                className="landing-button landing-button-text"
                href="#experience"
              >
                探索更多
                <ArrowDown size={17} />
              </a>
            </div>
            <div className="landing-hero-notes">
              <span>
                <Check size={14} /> 多客户端订阅
              </span>
              <span>
                <Check size={14} /> 清晰的用量管理
              </span>
            </div>
          </div>
          <OrbitalScene />
          <div className="landing-hero-bottom">
            <span>BUILT AROUND YOUR DIGITAL LIFE</span>
            <a href="#experience" aria-label="向下探索连接体验">
              <ArrowDown size={18} />
            </a>
            <span>EXPLORE / CONNECT / MANAGE</span>
          </div>
        </section>
        {showPlans && (
          <section
            id="plans"
            className="landing-plans landing-wrap"
            aria-labelledby="plans-title"
          >
            <h2 id="plans-title">套餐与价格</h2>
            {catalog.error ? (
              <p role="status" className="landing-plans-error">
                套餐暂时无法加载。
                <button type="button" onClick={catalog.refresh}>
                  重试
                </button>
              </p>
            ) : (
              <div className="landing-plan-grid">
                {catalog.data?.items.map((plan) => (
                  <PlanCard key={plan.id} plan={plan} />
                ))}
              </div>
            )}
          </section>
        )}
        <section
          className="landing-experience landing-wrap"
          id="experience"
          aria-labelledby="experience-title"
        >
          <div className="landing-section-heading">
            <div>
              <p className="landing-kicker">01 — THE EXPERIENCE</p>
              <h2 id="experience-title">
                复杂的连接，
                <br />
                简单地掌控。
              </h2>
            </div>
            <p>
              把分散的操作，留在同一个空间。
              <br />
              从获取订阅到查看用量，每一步都清晰。
            </p>
          </div>
          <div className="landing-features">
            <article className="landing-feature landing-feature-connect">
              <div className="landing-feature-art" aria-hidden="true">
                <div className="landing-device-ring" />
                <div className="landing-device-core">
                  <Globe2 size={38} strokeWidth={1.2} />
                </div>
                <span className="landing-device landing-device-one">
                  <MonitorSmartphone size={23} />
                </span>
                <span className="landing-device landing-device-two">
                  <Layers3 size={23} />
                </span>
                <span className="landing-device landing-device-three">
                  <Orbit size={22} />
                </span>
              </div>
              <div className="landing-feature-copy">
                <span className="landing-feature-tag">CONNECT</span>
                <h3>一份订阅，适配你的设备。</h3>
                <p>
                  选择与客户端匹配的订阅格式，复制、导入，即可开始。手机与电脑，各有顺手的连接方式。
                </p>
                <a href={signedIn ? "/app/subscription" : "/login"}>
                  管理我的订阅
                  <ArrowUpRight size={17} />
                </a>
              </div>
            </article>
            <article className="landing-feature landing-feature-manage">
              <div className="landing-control-art" aria-hidden="true">
                <div>
                  <span>YOUR WORKSPACE</span>
                  <ShieldCheck size={19} />
                </div>
                <div className="landing-control-line">
                  <i />
                  <i />
                  <i />
                  <i />
                  <i />
                  <i />
                  <i />
                  <i />
                  <i />
                  <i />
                  <i />
                  <i />
                </div>
                <div className="landing-control-tabs">
                  <span>订阅</span>
                  <span>用量</span>
                  <span>账单</span>
                </div>
              </div>
              <div className="landing-feature-copy">
                <span className="landing-feature-tag">IN CONTROL</span>
                <h3>每一份使用，都心中有数。</h3>
                <p>
                  查看套餐与到期时间，了解每日流量，管理订单和账户。需要帮助时，直接在用户中心提交工单。
                </p>
                <a href={signedIn ? "/app" : "/login"}>
                  前往用户中心
                  <ArrowUpRight size={17} />
                </a>
              </div>
            </article>
          </div>
        </section>
        <section
          className="landing-start landing-wrap"
          id="start"
          aria-labelledby="start-title"
        >
          <div className="landing-section-heading">
            <div>
              <p className="landing-kicker">02 — GET STARTED</p>
              <h2 id="start-title">准备好，即刻出发。</h2>
            </div>
            <a className="landing-inline-link" href={destination}>
              {action}
              <ArrowUpRight size={19} />
            </a>
          </div>
          <div className="landing-steps">
            {[
              [
                "01",
                "进入你的空间",
                site.registration_open
                  ? "注册账户，或登录已有账户，开启你的个人用户中心。"
                  : "登录已有账户，进入你的个人用户中心。",
              ],
              [
                "02",
                "选择适合的套餐",
                "在用户中心查看可选套餐与订阅周期，按自己的需要选择。",
              ],
              [
                "03",
                "导入，开始连接",
                "复制通用订阅链接，导入客户端即可获取对应配置。",
              ],
            ].map(([n, title, body]) => (
              <article key={n}>
                <span className="landing-step-number">
                  {n}
                  <ArrowRight size={20} />
                </span>
                <h3>{title}</h3>
                <p>{body}</p>
              </article>
            ))}
          </div>
        </section>
        <section
          className="landing-faq landing-wrap"
          id="questions"
          aria-labelledby="questions-title"
        >
          <div>
            <p className="landing-kicker">03 — GOOD TO KNOW</p>
            <h2 id="questions-title">
              出发前，
              <br />
              你可能想知道。
            </h2>
            <p className="landing-faq-note">
              更多使用说明，可在登录后的
              <br />
              「使用文档」中查看。
            </p>
          </div>
          <div className="landing-faq-list">
            {[
              [
                "如何获取我的订阅？",
                "登录后进入「我的订阅」，复制通用订阅链接并导入客户端。订阅需要有效的套餐授权，请妥善保管链接，不要与他人分享。",
              ],
              [
                "可以在手机和电脑上使用吗？",
                "可以选择适用于设备的代理客户端。请根据节点协议选择兼容版本；可用节点和设备限制以你购买的套餐为准。",
              ],
              [
                "在哪里查看剩余流量与到期时间？",
                "用户中心会显示当前套餐、已用流量及到期时间。「流量明细」可以查看每日上传和下载用量。",
              ],
              [
                "遇到连接或订单问题怎么办？",
                "请先查看站点使用文档。如果仍未解决，可在用户中心提交工单，附上客户端版本和错误描述，便于管理员协助处理。",
              ],
            ].map(([q, a]) => (
              <details key={q}>
                <summary>
                  {q}
                  <ChevronDown size={19} />
                </summary>
                <p>{a}</p>
              </details>
            ))}
          </div>
        </section>
        <section className="landing-final landing-wrap">
          <div className="landing-final-orbit" aria-hidden="true" />
          <p className="landing-kicker">THE NEXT STEP IS YOURS</p>
          <h2>下一站，从这里开始。</h2>
          <p>你的设备，你的节奏。开启属于你的连接。</p>
          <a
            className="landing-button landing-button-primary"
            href={destination}
          >
            {action}
            <ArrowRight size={18} />
          </a>
        </section>
      </main>
      <footer className="landing-footer landing-wrap">
        <a className="landing-brand" href="/">
          {brand}
        </a>
        <span>
          © {hongKongYear()} {site.site_name}
          <SoftwareCredit />
        </span>
        {site.tos_enabled && (
          <div>
            <a href={site.tos_url || "/terms"} rel="noopener noreferrer">
              服务条款
            </a>
          </div>
        )}
      </footer>
    </div>
  );
}
