import fs from "node:fs";
import path from "node:path";
import { spawn, execFileSync } from "node:child_process";
import { createRequire } from "node:module";
const require = createRequire(new URL("../web/package.json", import.meta.url));
const { chromium, webkit, expect } = require("@playwright/test");
const fixture = JSON.parse(fs.readFileSync(process.argv[3], "utf8"));
const env = { ...process.env, ASTRIVA_TELEGRAM_TEST_API: "http://127.0.0.1:9" };
for (const line of fs.readFileSync(fixture.test_env, "utf8").split("\n")) {
  if (line && !line.startsWith("#")) {
    const i = line.indexOf("=");
    env[line.slice(0, i)] = line.slice(i + 1);
  }
}
const db = new URL(env.DATABASE_URL);
if (!db.pathname.endsWith("_test")) throw Error("Isolated test DB required");
execFileSync(
  "psql",
  [
    "-h",
    db.hostname,
    "-p",
    db.port || "5432",
    "-U",
    decodeURIComponent(db.username),
    "-d",
    db.pathname.slice(1),
    "-v",
    "ON_ERROR_STOP=1",
  ],
  {
    input:
      'DELETE FROM rate_limits; UPDATE telegram_settings SET enabled=false; UPDATE security_settings SET config=config || \'{"smtp_host":""}\'::jsonb;',
    env: { ...env, PGPASSWORD: decodeURIComponent(db.password) },
    stdio: ["pipe", "ignore", "pipe"],
  },
);
const output = path.join(fixture.output, "telegram-domain-layout");
fs.mkdirSync(output, { recursive: true, mode: 0o700 });
const fd = fs.openSync(path.join(output, "server.log"), "w", 0o600);
const server = spawn(process.argv[2], ["serve"], {
  env,
  stdio: ["ignore", fd, fd],
});
const origin = env.ASTRIVA_ORIGIN;
async function geometry(page) {
  await expect
    .poll(() =>
      page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
    )
    .toBe(true);
  const rects = await page.locator(".security-grid > .card").evaluateAll((es) =>
    es.map((e) => {
      const r = e.getBoundingClientRect();
      return { x: r.x, y: r.y, w: r.width, h: r.height };
    }),
  );
  for (let i = 0; i < rects.length; i++)
    for (let j = i + 1; j < rects.length; j++) {
      const a = rects[i],
        b = rects[j];
      expect(
        Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x) > 1 &&
          Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y) > 1,
      ).toBe(false);
    }
}
try {
  for (let i = 0; i < 100; i++) {
    try {
      if ((await fetch(origin + "/api/health")).ok) break;
    } catch {}
    await new Promise((r) => setTimeout(r, 100));
  }
  for (const [engine, width, dark] of [
    [chromium, 1440, false],
    [chromium, 1024, false],
    [chromium, 390, true],
    [webkit, 320, false],
  ]) {
    const browser = await engine.launch({ headless: true });
    try {
      const ctx = await browser.newContext({
        baseURL: origin,
        viewport: { width, height: 1000 },
      });
      const p = await ctx.newPage();
      const errors = [];
      p.on("pageerror", (e) => errors.push(e.message));
      const login = await ctx.request.post("/api/login", {
        headers: { Origin: origin, "X-Requested-With": "Astriva" },
        data: { email: fixture.admin_email, password: fixture.admin_password },
      });
      expect(login.status()).toBe(200);
      let linked = true;
      await p.route("**/api/telegram/me", (r) =>
        r.fulfill({
          json: {
            enabled: true,
            guide: true,
            bot_id: 9001,
            binding: linked
              ? {
                  telegram_id: 1234567890123,
                  username:
                    "very_long_telegram_username_to_check_responsive_card_wrapping_12345",
                  bot_id: 9001,
                  bound_at: "2026-10-29T00:00:00Z",
                }
              : null,
          },
        }),
      );
      await p.route("**/api/telegram/bind-key", (r) =>
        r.fulfill({
          json: {
            key: "a".repeat(64),
            url: "https://t.me/astriva_test_bot?start=" + "a".repeat(64),
          },
        }),
      );
      await p.goto("/app/security");
      if (dark)
        await p.evaluate(
          () => (document.documentElement.dataset.mode = "dark"),
        );
      const card = p.getByRole("region", { name: "Telegram 账户绑定" });
      await expect(
        card.getByRole("heading", { name: "Telegram 绑定", exact: true }),
      ).toBeVisible();
      await expect(card.locator("dd")).toHaveCount(3);
      expect(
        await card
          .locator("dd")
          .evaluateAll(
            (es) =>
              new Set(es.map((e) => Math.round(e.getBoundingClientRect().x)))
                .size,
          ),
      ).toBe(1);
      expect(
        await card
          .locator("dd")
          .evaluateAll((es) =>
            es.every((e) => e.scrollWidth <= e.clientWidth + 1),
          ),
      ).toBe(true);
      expect(
        await card
          .locator(".section-title > svg")
          .evaluate((e) => e.getBoundingClientRect().width),
      ).toBe(20);
      await expect(card.getByText("接收账户、套餐与工单通知")).toHaveCount(0);
      await geometry(p);
      expect(
        await p
          .locator(".security-grid")
          .evaluate((e) => getComputedStyle(e).columnCount),
      ).toBe(width > 800 ? "2" : "1");
      if (width > 800) {
        const heights = await p
          .locator(".security-grid > .card")
          .evaluateAll((es) => es.map((e) => e.getBoundingClientRect().height));
        expect(Math.max(...heights) - Math.min(...heights)).toBeGreaterThan(40);
      }
      await p.screenshot({
        path: path.join(output, `security-${engine.name()}-${width}.png`),
        fullPage: true,
      });
      await card
        .getByRole("button", { name: "解绑或切换 Telegram 账户" })
        .click();
      await expect(
        card.getByLabel("解绑邮箱验证码", { exact: true }),
      ).toBeVisible();
      await geometry(p);
      await card.getByRole("button", { name: "取消", exact: true }).click();
      linked = false;
      await p.reload();
      await card
        .getByRole("button", { name: "生成 Telegram 绑定密钥" })
        .click();
      await expect(card.getByLabel("一次性绑定密钥")).toHaveValue(
        "a".repeat(64),
      );
      await expect(
        card.getByRole("link", { name: "打开机器人并绑定" }),
      ).toHaveAttribute("href", /^https:\/\/t.me\//);
      await geometry(p);
      let domains = [
        {
          id: 1,
          origin: "https://access.example.test",
          enabled: true,
          checked_at: "2026-10-29T00:00:00Z",
          dns_ok: true,
          https_ok: true,
          detail: "连接正常。",
        },
        {
          id: 2,
          origin: "https://" + "long-domain-".repeat(5) + "test.example.test",
          enabled: false,
          checked_at: "2026-10-29T00:00:00Z",
          dns_ok: false,
          https_ok: false,
          detail: "解析结果与面板地址不一致，请检查域名解析记录。".repeat(4),
        },
        {
          id: 3,
          origin: "https://pending.example.test",
          enabled: false,
          checked_at: null,
          dns_ok: false,
          https_ok: false,
          detail: "",
        },
      ];
      const actions = [];
      await p.route("**/api/admin/domains**", async (route) => {
        const req = route.request(),
          url = new URL(req.url()),
          id = Number(url.pathname.split("/")[4]);
        actions.push({ method: req.method(), path: url.pathname });
        if (req.method() === "GET")
          return route.fulfill({ json: { primary: origin, domains } });
        if (req.method() === "POST" && url.pathname.endsWith("/check")) {
          await new Promise((r) => setTimeout(r, 250));
          domains = domains.map((d) =>
            d.id === id
              ? {
                  ...d,
                  dns_ok: true,
                  https_ok: true,
                  checked_at: "2026-10-29T00:00:00Z",
                  detail: "连接正常。",
                }
              : d,
          );
        }
        if (req.method() === "PUT")
          domains = domains.map((d) =>
            d.id === id ? { ...d, ...req.postDataJSON() } : d,
          );
        if (req.method() === "DELETE")
          domains = domains.filter((d) => d.id !== id);
        return route.fulfill({ json: { ok: true } });
      });
      await p.goto("/admin/settings");
      await p.getByRole("tab", { name: "绑定域名", exact: true }).click();
      if (dark)
        await p.evaluate(
          () => (document.documentElement.dataset.mode = "dark"),
        );
      await expect(p.locator(".domain-row")).toHaveCount(3);
      await expect(
        p.getByRole("heading", { name: "已绑定域名" }),
      ).toBeVisible();
      expect(
        await p
          .locator(".domain-row")
          .evaluateAll((es) =>
            es.every(
              (e) =>
                getComputedStyle(e).borderTopWidth === "1px" &&
                getComputedStyle(e).borderTopColor !== "rgba(0, 0, 0, 0)" &&
                e.scrollWidth <= e.clientWidth + 1,
            ),
          ),
      ).toBe(true);
      expect(
        await p
          .locator(".domain-actions button")
          .evaluateAll((es) =>
            es.every(
              (e) =>
                e.getBoundingClientRect().height >= 38 &&
                getComputedStyle(e).borderTopWidth === "1px",
            ),
          ),
      ).toBe(true);
      await geometry(p);
      await p.screenshot({
        path: path.join(output, `domains-${engine.name()}-${width}.png`),
        fullPage: true,
      });
      const second = p
        .locator(".domain-row")
        .filter({ hasText: "long-domain-" });
      await expect(
        second.getByRole("button", { name: "启用", exact: true }),
      ).toBeDisabled();
      await expect(second.locator(".badge")).toHaveClass(/red/);
      await second.getByRole("button", { name: "检查连接" }).click();
      await expect(
        second.getByRole("button", { name: "启用", exact: true }),
      ).toBeEnabled();
      await second.getByRole("button", { name: "启用", exact: true }).click();
      await expect(second.locator(".badge")).toContainText("已启用");
      await second.getByRole("button", { name: "停用", exact: true }).click();
      await expect(second.locator(".badge")).toContainText("未启用");
      p.once("dialog", (d) => d.accept());
      await second.getByRole("button", { name: "删除", exact: true }).click();
      await expect(p.locator(".domain-row")).toHaveCount(2);
      expect(
        actions.some((a) => a.method === "POST" && a.path.endsWith("/2/check")),
      ).toBe(true);
      expect(
        actions.some((a) => a.method === "DELETE" && a.path.endsWith("/2")),
      ).toBe(true);
      expect(errors).toEqual([]);
      await ctx.close();
      console.log(
        `PASS ${engine.name()} ${width}px: Telegram natural-height cards, long text, bind/unlink expansion; domain separation, buttons and actions`,
      );
    } finally {
      await browser.close();
    }
  }
  console.log("Layout artifacts:", output);
} finally {
  server.kill("SIGTERM");
  await new Promise((r) => server.once("exit", r));
  fs.closeSync(fd);
}
