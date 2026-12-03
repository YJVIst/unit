// Destructive fixture setup is restricted to a dedicated *_test database.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawn, spawnSync } from "node:child_process";
import { createRequire } from "node:module";
const require = createRequire(new URL("../web/package.json", import.meta.url));
const { chromium, expect } = require("@playwright/test");
const env = { ...process.env };
if (env.ASTRIVA_TEST_ENV)
  for (const line of fs.readFileSync(env.ASTRIVA_TEST_ENV, "utf8").split("\n")) {
    if (line && !line.startsWith("#")) {
      const i = line.indexOf("=");
      env[line.slice(0, i)] = line.slice(i + 1);
    }
  }
const db = new URL(env.DATABASE_URL);
if (!db.pathname.endsWith("_test"))
  throw Error("Refusing to use a non-test database");
const binary = path.resolve(process.argv[2]);
const origin = env.ASTRIVA_ORIGIN || "http://127.0.0.1:18221";
if (!origin.startsWith("http://127.0.0.1:"))
  throw Error("Browser tests require loopback HTTP");
const output = fs.mkdtempSync(path.join(os.tmpdir(), "astriva-browser-"));
fs.chmodSync(output, 0o700);
const sql = spawnSync(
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
    env: { ...env, PGPASSWORD: decodeURIComponent(db.password) },
    input: "DROP SCHEMA public CASCADE; CREATE SCHEMA public;",
    encoding: "utf8",
  },
);
if (sql.status !== 0) throw Error(sql.stderr);
const credentials = path.join(output, "admin.txt");
const init = spawnSync(
  binary,
  ["init-admin", "--email", "admin@example.test", "--credentials", credentials],
  { env, encoding: "utf8" },
);
if (init.status !== 0) throw Error(init.stderr);
const adminPassword = fs
  .readFileSync(credentials, "utf8")
  .split("初始密码：")[1]
  .split("\n")[0];
const log = fs.openSync(path.join(output, "server.log"), "w", 0o600);
const server = spawn(binary, ["serve"], { env, stdio: ["ignore", log, log] });
let browser;
const errors = [];
async function pageFor(context) {
  const page = await context.newPage();
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (msg) => {
    if (
      msg.type() === "error" &&
      /Content Security Policy|Refused to/.test(msg.text())
    )
      errors.push(msg.text());
  });
  return page;
}
async function login(page, email, password, admin = false) {
  await page.goto(origin + (admin ? "/admin/login" : "/login"));
  await page.getByLabel("邮箱地址").fill(email);
  await page.getByLabel("密码", { exact: true }).fill(password);
  await page
    .getByRole("button", {
      name: "登 录",
      exact: true,
    })
    .click();
  await expect(page).toHaveURL(origin + "/app");
  if(admin){await page.getByRole("button",{name:"管理后台",exact:true}).click();await expect(page).toHaveURL(origin+"/admin");}
}
async function noOverflow(page) {
  // Viewport emulation and responsive media queries settle on the next frame.
  await expect
    .poll(() =>
      page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
    )
    .toBe(true);
}
try {
  for (let i = 0; i < 100; i++) {
    try {
      if ((await fetch(origin + "/api/health")).ok) break;
    } catch {}
    await new Promise((r) => setTimeout(r, 100));
    if (i === 99) throw Error("Server startup failed");
  }
  browser = await chromium.launch({ headless: true, args: ["--no-sandbox"] });
  const member = await browser.newContext({
    viewport: { width: 1440, height: 1000 },
    locale: "zh-CN",
    reducedMotion: "reduce",
  });
  const user = await pageFor(member);
  const password = "Browser-user-password-2026";
  const newPassword = "Updated-user-password-2026";
  // Auth layout is split on desktop and a single form on small screens.
  for (const route of ["/login", "/register"]) {
    await user.goto(origin + route);
    await expect(user.locator(".auth-form")).toBeVisible();
    for (const width of [1440, 390]) for (const theme of ["default"]) for (const mode of ["light", "dark"]) {
      await user.setViewportSize({ width, height: 1000 });
      await user.evaluate(({ theme, mode }) => { document.documentElement.dataset.theme = theme; document.documentElement.dataset.mode = mode; }, { theme, mode });
      await expect.poll(() => user.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
      const palette = await user.evaluate(() => ["--canvas", "--surface", "--raised", "--text", "--muted", "--line", "--accent"].map(k => getComputedStyle(document.documentElement).getPropertyValue(k).trim()));
      expect(palette[6]).toBe(mode === "dark" ? "#f0a07e" : "#b45137");
      expect(palette[1]).toBe(mode === "dark" ? "#1c2d36" : "#ffffff");
      if (width > 800) {
        const left = await user.locator(".auth-story").boundingBox(), right = await user.locator(".auth-main").boundingBox();
        expect(left.x + left.width).toBeLessThanOrEqual(right.x + 1);
      } else await expect(user.locator(".auth-story")).toBeHidden();
      const inside = await user.locator(".password-input").evaluateAll(elements => elements.every(e => {
        const i = e.querySelector("input").getBoundingClientRect(), icon = e.querySelector(":scope > svg").getBoundingClientRect();
        return icon.left > i.left && icon.right < i.right && Math.abs(icon.top + icon.height/2 - i.top - i.height/2) < 1;
      }));
      expect(inside).toBe(true);
      await user.screenshot({ path: path.join(output, `auth-${route.slice(1)}-${width}-${theme}-${mode}.png`), fullPage: true });
    }
  }
  await user.setViewportSize({ width: 1440, height: 1000 });
  await user.evaluate(() => { document.documentElement.dataset.theme = "default"; document.documentElement.dataset.mode = "light"; });
  await user.getByLabel("昵称").fill("浏览器用户");
  await user.getByLabel("邮箱地址").fill("browser@example.test");
  await user.getByLabel("密码", { exact: true }).fill(password);
  await user.getByLabel("确认密码", { exact: true }).fill("Mismatched-password-2026");
  await user.getByRole("button", { name: "创建账户", exact: true }).click();
  await expect(user.getByText("两次输入的密码不一致", { exact: true })).toBeVisible();
  await user.getByLabel("确认密码", { exact: true }).fill(password);
  await user.getByRole("button", { name: "创建账户", exact: true }).click();
  await expect(user).toHaveURL(origin + "/login");
  await expect(user.getByText("注册成功，请使用邮箱和密码登录。", { exact: true })).toBeVisible();
  expect((await member.request.get(origin + "/api/me")).status()).toBe(401);
  await login(user, "browser@example.test", password);
  await expect(
    user.getByRole("heading", { name: "你好，浏览器用户" }),
  ).toBeVisible();
  await user.screenshot({
    path: path.join(output, "member-desktop.png"),
    fullPage: true,
  });
  await user.goto(origin + "/admin/users");
  await expect(user).toHaveURL(origin + "/app");
  await user.getByRole("button", { name: "账户安全", exact: true }).click();
  await user.getByLabel("昵称").fill("更新昵称");
  await user.getByRole("button", { name: "保存资料" }).click();
  await expect(user.getByRole("status")).toContainText("个人资料已更新");
  await user.getByLabel("当前密码", { exact: true }).fill(password);
  await user.getByLabel("新密码", { exact: true }).fill(newPassword);
  await user.getByLabel("确认新密码", { exact: true }).fill(newPassword);
  await user.getByRole("button", { name: "更新密码" }).click();
  await expect(user.getByText("密码已修改，请使用新密码登录")).toBeVisible();
  await login(user, "browser@example.test", newPassword);
  await expect(
    user.getByRole("heading", { name: "你好，更新昵称" }),
  ).toBeVisible();
  console.log(
    "PASS browser registration, protected routes, profile update and password rotation",
  );
  const admins = await browser.newContext({
    viewport: { width: 1440, height: 1000 },
    locale: "zh-CN",
    reducedMotion: "reduce",
  });
  const admin = await pageFor(admins);
  await login(admin, "admin@example.test", adminPassword, true);
  await admin.getByRole("button", { name: "用户管理", exact: true }).click();
  await admin.getByRole("button", { name: "创建用户", exact: true }).click();
  await expect(admin.getByRole("dialog")).toBeVisible();
  await admin.keyboard.press("Escape");
  await expect(admin.getByRole("dialog")).toHaveCount(0);
  await admin.getByRole("button", { name: "创建用户", exact: true }).click();
  const dialog = admin.getByRole("dialog");
  await dialog.getByLabel("昵称").fill("管理创建用户");
  await dialog.getByLabel("邮箱地址").fill("created@example.test");
  await dialog.getByLabel("密码", { exact: true }).fill(password);
  await dialog.getByRole("button", { name: "创建用户", exact: true }).click();
  await expect(admin.getByRole("dialog")).toHaveCount(0);
  await admin.getByLabel("搜索用户").fill("browser@example.test");
  let row = admin.getByRole("row").filter({ hasText: "browser@example.test" });
  await expect(row).toHaveCount(1);
  await row.getByRole("button", {name:/用户操作：/}).click();
  await admin.getByRole("menuitem", {name:"用户设置",exact:true}).click();
  await expect(admin.getByRole("dialog")).toBeVisible();
  await admin.getByRole("switch", {name:"账户启用",exact:true}).click();
  await admin.getByRole("button", {name:"保存用户设置",exact:true}).click();
  await expect(admin.getByRole("dialog")).toHaveCount(0);
  await expect(row.getByText("已停用",{exact:true})).toBeVisible();
  await user.reload();
  await expect(user.getByRole("heading", { name: "欢迎回来" })).toBeVisible();
  await row.getByRole("button", {name:/用户操作：/}).click();
  await admin.getByRole("menuitem", {name:"用户设置",exact:true}).click();
  await admin.getByRole("switch", {name:"账户启用",exact:true}).click();
  await admin.getByRole("button", {name:"保存用户设置",exact:true}).click();
  await expect(admin.getByRole("dialog")).toHaveCount(0);
  await expect(row.getByText("已启用",{exact:true})).toBeVisible();
  await login(user, "browser@example.test", newPassword);
  console.log(
    "PASS administrator creates, searches, disables and restores accounts; disabled browser session is rejected",
  );
  await admin.getByRole("button", { name: "站点设置", exact: true }).click();
  await admin
    .getByLabel("用户公告")
    .fill("<script>window.__xss=true</script> 欢迎验收");
  await admin.getByRole("switch", { name: "允许新用户注册" }).click();
  await admin.getByRole("button", { name: "保存设置" }).click();
  await expect(admin.getByRole("status")).toContainText("站点设置已保存");
  await user.reload();
  await expect(
    user.getByText("<script>window.__xss=true</script> 欢迎验收", {
      exact: true,
    }),
  ).toBeVisible();
  expect(await user.evaluate(() => window.__xss)).toBeUndefined();
  const anonymous = await browser.newContext({ reducedMotion: "reduce" });
  const guest = await pageFor(anonymous);
  await guest.goto(origin + "/register");
  await expect(
    guest.getByRole("heading", { name: "注册暂未开放" }),
  ).toBeVisible();
  await admin.getByRole("button", { name: "操作记录", exact: true }).click();
  await expect(
    admin.getByRole("cell", { name: /更新站点设置.*站点配置/ }),
  ).toBeVisible();
  console.log(
    "PASS site settings, registration closure, persistent announcement escaping and audit screen",
  );
  // Exercise package/node/grant forms against the actual API and database.
  const identity = await (await admins.request.get(origin + "/api/me")).json();
  const fixture = await admins.request.post(origin + "/api/admin/servers", {
    headers: {
      Origin: origin,
      "X-Requested-With": "Astriva",
      "X-CSRF-Token": identity.csrf,
    },
    data: {
      name: "浏览器测试服务器",
      host: "192.0.2.10",
      ssh_port: 22,
      fingerprint: "SHA256:" + "A".repeat(43),
      enabled: true,
    },
  });
  expect(fixture.status()).toBe(200);
  await admin.getByRole("button", { name: "套餐管理", exact: true }).click();
  await admin.getByRole("button", { name: "创建套餐", exact: true }).click();
  await admin.getByLabel("套餐名称").fill("浏览器测试套餐");
  await admin.getByLabel("套餐流量（GB）").fill("12.5");
  await expect(admin.getByLabel("有效天数")).toHaveCount(0);
  const quotaRow = admin.locator(".form-columns").filter({
    has: admin.getByLabel("套餐流量（GB）"),
  });
  await quotaRow.getByLabel("连接设备限制", { exact: true }).fill("2");
  await admin.getByLabel("月付价格（元）").fill("10");
  await admin
    .getByRole("dialog")
    .getByRole("button", { name: "保存", exact: true })
    .click();
  await expect(admin.getByRole("dialog")).toHaveCount(0);
  await expect(
    admin.getByRole("heading", { name: "浏览器测试套餐", exact: true }),
  ).toBeVisible();
  await admin.screenshot({
    path: path.join(output, "plans-desktop.png"),
    fullPage: true,
  });
  await admin.getByRole("button", { name: "节点管理", exact: true }).click();
  await admin.getByRole("button", { name: "添加节点", exact: true }).click();
  await expect(admin.getByRole("heading", { name: "选择节点协议" })).toBeVisible();
  await admin.getByRole("button", { name: "AnyTLS TLS 加密连接" }).click();
  await admin.getByLabel("节点名称",{exact:true}).fill("浏览器 AnyTLS");
  await admin
    .getByLabel("所属服务器")
    .selectOption({ label: "浏览器测试服务器 · 192.0.2.10" });
  await admin.getByLabel("连接地址", { exact: false }).fill("node.example.test");
  await admin.getByLabel("连接端口", { exact: false }).fill("24443");
  await admin.getByLabel("证书域名", { exact: true }).fill("node.example.test");
  await admin.getByLabel("浏览器测试套餐", { exact: false }).check();
  const packageCard = admin.locator('.plan-option').filter({hasText:'浏览器测试套餐'});
  await expect(packageCard).toHaveClass(/selected/);
  await packageCard.locator('b').click();
  await expect(packageCard.locator('input')).not.toBeChecked();
  await packageCard.locator('b').click();
  await expect(packageCard.locator('input')).toBeChecked();
  await expect(admin.locator('.node-section-divider')).toBeVisible();
  await admin.locator('.plan-checkboxes').scrollIntoViewIfNeeded();
  await admin.screenshot({path:path.join(output,'node-package-cards.png'),fullPage:true});
  await admin.setViewportSize({width:390,height:844});
  expect(await admin.locator('.plan-checkboxes').evaluate(el=>getComputedStyle(el).gridTemplateColumns.split(' ').length)).toBe(1);
  await admin.locator('.node-section-divider').scrollIntoViewIfNeeded();
  await noOverflow(admin);
  await admin.screenshot({path:path.join(output,'node-package-cards-mobile.png'),fullPage:true});
  await admin.setViewportSize({width:1440,height:1000});
  await expect(
    admin.getByRole("switch", { name: "允许不安全连接" }),
  ).toHaveAttribute("aria-checked", "false");
  await admin
    .getByText("AnyTLS Padding Scheme 填充方案", { exact: true })
    .click();
  await admin
    .getByLabel("Padding Scheme", { exact: false })
    .fill("stop=2\n0=30-30\n1=100-200");
  await admin
    .getByRole("dialog")
    .getByRole("button", { name: "保存", exact: true })
    .click();
  await expect(admin.getByRole("dialog")).toHaveCount(0);
  await expect(
    admin.locator("tbody tr td:first-child").filter({hasText:"浏览器 AnyTLS"}),
  ).toBeVisible();
  await admin.screenshot({
    path: path.join(output, "nodes-desktop.png"),
    fullPage: true,
  });
  const nodeList=await (await admins.request.get(origin+'/api/admin/nodes')).json();
  const originalNode=nodeList.items[0];
  const nodePayload=Object.fromEntries(['name','server_id','address','port','sni','insecure','padding','cert_mode','cert_domain','acme_email','certificate','enabled','plan_ids'].map(k=>[k,originalNode[k]]));
  const extraNode=await admins.request.post(origin+'/api/admin/nodes',{headers:{Origin:origin,'X-Requested-With':'Astriva','X-CSRF-Token':identity.csrf},data:{...nodePayload,name:'排序测试节点',port:24444,private_key:''}});
  expect(extraNode.status()).toBe(200);await admin.reload();
  const firstRow=admin.getByRole('row').filter({hasText:'浏览器 AnyTLS'});const secondRow=admin.getByRole('row').filter({hasText:'排序测试节点'});
  await firstRow.dragTo(secondRow);
  await expect(admin.locator('tbody tr').first()).toContainText('排序测试节点');
  await admin.getByLabel('筛选节点名称',{exact:true}).fill('排序测试');
  await expect(admin.locator('tbody tr')).toHaveCount(1);
  await admin.getByLabel('筛选绑定套餐',{exact:true}).selectOption({label:'浏览器测试套餐'});
  await expect(admin.locator('tbody tr')).toHaveCount(1);
  console.log('PASS node filtering and drag order persistence');
  await admin.getByRole("button", { name: "用户管理", exact: true }).click();
  await admin.getByLabel("搜索用户",{exact:true}).fill("browser@example.test");
  row=admin.getByRole("row").filter({hasText:"browser@example.test"});
  await row.getByRole("button", {name:/用户操作：/}).click();
  await admin.getByRole("menuitem", {name:"用户设置",exact:true}).click();
  await admin.getByLabel("套餐计划",{exact:true}).selectOption({label:"浏览器测试套餐"});
  const expiryValue=await admin.getByLabel("到期时间",{exact:true}).inputValue();
  expect(Math.abs(new Date(expiryValue + "+08:00").getTime()-Date.now()-30*86400000)).toBeLessThan(65000);
  await admin.getByLabel("余额（元）",{exact:true}).fill("100");
  await admin.screenshot({path:path.join(output,"user-settings-drawer.png"),fullPage:true});
  await admin.getByRole("button",{name:"保存用户设置",exact:true}).click();
  await expect(admin.getByRole("dialog")).toHaveCount(0);
  await expect(row.getByText("浏览器测试套餐",{exact:true})).toBeVisible();
  await user.reload();
  await user.getByRole("button", { name: "我的订阅", exact: true }).click();
  await expect(
    user.getByRole("heading", { name: "授权节点", exact: true }),
  ).toBeVisible();
  await expect(
    user.getByRole("cell", { name: "浏览器 AnyTLS", exact: true }),
  ).toBeVisible();
  await expect(user.getByRole("columnheader",{name:"连接地址",exact:true})).toHaveCount(0);
  await expect(user.getByRole("columnheader",{name:"SNI",exact:true})).toHaveCount(0);
  const downloadPromise = user.waitForEvent("download");
  await expect(user.locator(".client-subscription-row")).toHaveCount(1);
  await user.getByRole("link", { name: "下载通用订阅", exact: true }).click();
  const download = await downloadPromise;
  await download.saveAs(path.join(output, "subscription.txt"));
  const exported = Buffer.from(fs.readFileSync(path.join(output, "subscription.txt"), "utf8"), "base64").toString("utf8");
  expect(exported).toContain("anytls://");
  await user.screenshot({
    path: path.join(output, "subscription-desktop.png"),
    fullPage: true,
  });
  console.log(
    "PASS real package/node/grant forms, padding, secure TLS default and downloadable user subscription",
  );
  await admin.getByRole("button", { name: "服务器管理", exact: true }).click();
  await admin.getByRole("button", { name: "手动接入", exact: true }).click();
  await admin.getByRole("button",{name:"确认操作",exact:true}).click();
  await expect(admin.getByLabel("安装命令",{exact:true})).toHaveValue(/curl.*install/);
  await admin.getByRole("button",{name:"完成",exact:true}).click();
  console.log("PASS short-lived manual agent installation command dialog");
  await user.getByRole("button",{name:"购买套餐",exact:true}).click();
  await expect(user.locator(".plan-card")).not.toContainText("¥");
  await user.getByRole("button",{name:"选择套餐",exact:true}).click();
  await user.getByRole("button",{name:/月付/}).click();
  await user.getByRole("button",{name:"创建订单",exact:true}).click();
  await expect(user.getByRole("heading",{name:"选择支付方式",exact:true})).toBeVisible();
  await user.getByRole("button",{name:"确认余额支付",exact:true}).click();
  await expect(user.getByRole("table").getByText("已支付",{exact:true})).toBeVisible();
  await user.getByRole("button",{name:"我的余额",exact:true}).click();
  await expect(user.getByText("¥90.00",{exact:true}).first()).toBeVisible();
  await user.getByRole("button",{name:"我的邀请",exact:true}).click();
  await user.getByRole("button",{name:"生成邀请码",exact:true}).click();
  await expect(user.getByText("可使用",{exact:true})).toBeVisible();
  await user.screenshot({path:path.join(output,"invitations.png"),fullPage:true});
  await admin.getByRole("button",{name:"订单管理",exact:true}).click();
  await expect(admin.getByRole("table").getByText("已支付",{exact:true})).toBeVisible();
  await admin.screenshot({path:path.join(output,"orders.png"),fullPage:true});
  await admin.getByRole("button",{name:"站点设置",exact:true}).click();
  await admin.getByRole("tab",{name:"邀请返现",exact:true}).click();
  await admin.getByLabel("邀请购买返现比例（%）",{exact:true}).fill("20");
  await admin.getByRole("button",{name:"保存配置",exact:true}).click();
  await expect(admin.getByRole("status")).toContainText("配置已保存");
  await admin.screenshot({path:path.join(output,"invitation-settings.png"),fullPage:true});
  console.log("PASS balance purchase, paid order, wallet debit, invite creation and settings tabs");
  await admin.getByRole('button',{name:'节点管理',exact:true}).click();
  await expect(admin.getByRole('button',{name:/上移|下移/})).toHaveCount(0);
  await admin.getByRole('row').filter({hasText:'浏览器 AnyTLS'}).getByRole('button',{name:'编辑',exact:true}).click();
  await admin.getByLabel('节点流量倍率',{exact:true}).fill('2.5');
  await admin.getByRole('dialog').getByRole('button',{name:'保存',exact:true}).click();
  await expect(admin.getByRole('dialog')).toHaveCount(0);
  await expect(admin.getByRole('row').filter({hasText:'浏览器 AnyTLS'})).toContainText('2.5 倍');
  await user.getByRole('button',{name:'我的订阅',exact:true}).click();
  await expect(user.getByRole('button',{name:'续费订阅',exact:true})).toBeVisible();
  await expect(user.getByRole('row').filter({hasText:'浏览器 AnyTLS'})).toContainText('2.5 倍');
  await user.getByRole('button',{name:'续费订阅',exact:true}).click();
  await expect(user.getByRole('dialog')).toContainText('续费仅延长有效期');
  await user.getByRole('dialog').getByRole('button',{name:'关闭',exact:true}).click();
  await admin.getByRole('button',{name:'支付配置',exact:true}).click();
  for(const type of ['alipay','wxpay']){
    await admin.getByRole('button',{name:'添加支付方式',exact:true}).click();
    await admin.getByLabel('支付类型',{exact:true}).selectOption(type);
    await admin.getByLabel('支付接口地址',{exact:true}).fill('https://merchant.example.test');
    await admin.getByLabel('商户 ID',{exact:true}).fill('1001');
    await admin.getByLabel('商户密钥',{exact:true}).fill('browser-fixture-key');
    await admin.getByRole('button',{name:'保存支付配置',exact:true}).click();
    await expect(admin.getByRole('dialog')).toHaveCount(0);
  }
  await expect(admin.getByRole('heading',{name:'微信支付',exact:true})).toBeVisible();
  await user.getByRole('button',{name:'购买套餐',exact:true}).click();
  await user.getByRole('button',{name:'选择套餐',exact:true}).click();
  await user.getByRole('button',{name:/月付/}).click();
  await user.getByRole('button',{name:'创建订单',exact:true}).click();
  await user.getByRole('switch',{name:/使用余额抵扣/}).click();
  await user.locator('.payment-option').first().click();
  await user.getByRole('button',{name:'确认并前往支付',exact:true}).click();
  await expect(user.getByRole('link',{name:'打开安全收银台',exact:true})).toHaveAttribute('href',/^https:\/\/merchant.example.test/);
  await user.reload();
  await expect(user.getByText(/已锁定支付方式：支付宝/)).toBeVisible();
  await expect(user.getByRole('button',{name:'继续支付',exact:true})).toBeEnabled();
  await expect(user.getByRole('radio')).toHaveCount(0);
  await expect(user.locator('.order-breakdown>div').filter({hasText:'需在线支付'})).toContainText('¥10.00');
  await user.getByRole('button',{name:'返回我的订单',exact:true}).click();
  await user.getByRole('row').filter({hasText:'待支付'}).getByRole('button',{name:'取消',exact:true}).click();
  await expect(user.getByRole('table').getByText('已取消',{exact:true})).toBeVisible();
  console.log('PASS checkout reload retains locked method and external amount without starting another payment');

  await admin.getByRole('button',{name:'优惠券管理',exact:true}).click();
  await admin.getByRole('button',{name:'创建优惠券',exact:true}).click();
  await admin.getByLabel('优惠码',{exact:true}).fill('BROWSER20');
  await admin.getByLabel('优惠券名称',{exact:true}).fill('浏览器八折');
  await admin.getByLabel('减免比例（%）',{exact:true}).fill('20');
  await admin.getByRole('button',{name:'保存优惠券',exact:true}).click();
  await expect(admin.getByRole('dialog')).toHaveCount(0);
  await expect(admin.getByRole('table')).toContainText('BROWSER20');
  await admin.getByRole('button',{name:'审计管理',exact:true}).click();
  await admin.getByRole('button',{name:'屏蔽端口 22',exact:true}).click();
  await admin.getByRole('button',{name:'保存并下发规则',exact:true}).click();
  await expect(admin.getByRole('table')).toContainText('屏蔽 SSH 目标端口');
  await user.getByRole('button',{name:'我的工单',exact:true}).click();
  await user.getByRole('button',{name:'新建工单',exact:true}).click();
  await user.getByLabel('工单主题',{exact:true}).fill('订阅使用咨询');
  await user.getByLabel('优先级',{exact:true}).selectOption('2');
  await user.getByLabel('工单内容',{exact:true}).fill('<script>window.pwned=true</script> 请帮助检查');
  await user.getByRole('button',{name:'发送工单',exact:true}).click();
  await expect(user.locator('.ticket-thread')).toContainText('<script>window.pwned=true</script>');
  expect(await user.evaluate(()=>window.pwned)).toBeUndefined();
  await user.getByRole('dialog').getByRole('button',{name:'关闭',exact:true}).click();
  await admin.getByRole('button',{name:'工单管理',exact:true}).click();
  await expect(admin.getByRole('button',{name:'新建工单',exact:true})).toHaveCount(0);
  await expect(admin.getByRole('row').filter({hasText:'订阅使用咨询'})).toContainText('高');
  await admin.getByRole('row').filter({hasText:'订阅使用咨询'}).getByRole('button',{name:'查看',exact:true}).click();
  await admin.getByLabel('工单内容',{exact:true}).fill('请导入客户端对应的订阅链接。');
  await admin.getByRole('button',{name:'发送回复',exact:true}).click();
  await expect(admin.locator('.ticket-thread')).toContainText('请导入客户端对应的订阅链接');
  await expect(admin.locator('.ticket-message.own')).toContainText('请导入客户端');
  await expect(admin.locator('.ticket-message.peer')).toContainText('<script>');
  await user.getByRole('row').filter({hasText:'订阅使用咨询'}).getByRole('button',{name:'查看',exact:true}).click();
  await expect(user.locator('.ticket-message.own')).toContainText('<script>');
  await expect(user.locator('.ticket-message.peer')).toContainText('请导入客户端');
  for (const [who,p] of [['user',user],['admin',admin]]) for (const width of [1440,390]) {
    await p.setViewportSize({width,height:1000});await noOverflow(p);
    await expect.poll(async()=>{
      const own=await p.locator('.ticket-message.own').boundingBox(),peer=await p.locator('.ticket-message.peer').boundingBox();
      return own.x+own.width>peer.x+peer.width;
    }).toBe(true);
    await p.screenshot({path:path.join(output,`ticket-${who}-${width}.png`),fullPage:true});
  }
  await user.getByRole('button',{name:'关闭工单',exact:true}).click();
  await expect(user.locator('.ticket-closed')).toBeVisible();
  await user.getByRole('dialog').getByRole('button',{name:'关闭',exact:true}).click();
  await user.getByRole('group',{name:'工单状态筛选'}).getByRole('button',{name:/已关闭/}).click();
  await expect(user.getByRole('table')).toContainText('订阅使用咨询');
  await user.getByRole('group',{name:'工单状态筛选'}).getByRole('button',{name:/处理中/}).click();
  await expect(user.getByRole('table')).not.toContainText('订阅使用咨询');
  const historySeed=spawnSync('psql',['-h',db.hostname,'-p',db.port||'5432','-U',decodeURIComponent(db.username),'-d',db.pathname.slice(1),'-v','ON_ERROR_STOP=1'],{env:{...env,PGPASSWORD:decodeURIComponent(db.password)},input:"INSERT INTO ticket_messages(ticket_id,user_id,body) SELECT t.id,t.user_id,'历史记录 '||g FROM tickets t CROSS JOIN generate_series(1,105) g WHERE t.subject='订阅使用咨询'",encoding:'utf8'});
  if(historySeed.status!==0) throw Error(historySeed.stderr);
  await user.getByRole('group',{name:'工单状态筛选'}).getByRole('button',{name:/已关闭/}).click();
  await user.getByRole('row').filter({hasText:'订阅使用咨询'}).getByRole('button',{name:'查看',exact:true}).click();
  await expect(user.locator('.ticket-message')).toHaveCount(100);
  await user.getByRole('button',{name:'加载更早消息',exact:true}).click();
  await expect(user.locator('.ticket-message')).toHaveCount(107);
  await expect(user.getByRole('button',{name:'加载更早消息',exact:true})).toHaveCount(0);
  const ticketNumber=(await user.getByRole('row').filter({hasText:'订阅使用咨询'}).locator('td').first().innerText()).replace('#','');
  const linkContext=await browser.newContext(),linkPage=await pageFor(linkContext);
  await linkPage.goto(origin+'/app/tickets?ticket='+ticketNumber);
  await linkPage.getByLabel('邮箱地址').fill('browser@example.test');
  await linkPage.getByLabel('密码',{exact:true}).fill(newPassword);
  await linkPage.getByRole('button',{name:'登 录',exact:true}).click();
  await expect(linkPage.getByRole('dialog')).toContainText('订阅使用咨询');
  await expect(linkPage).toHaveURL(origin+'/app/tickets?ticket='+ticketNumber);
  await linkContext.close();

  await user.getByRole('dialog').getByRole('button',{name:'关闭',exact:true}).click();
  await user.setViewportSize({width:1440,height:1000});await admin.setViewportSize({width:1440,height:1000});

  await admin.getByRole('dialog').getByRole('button',{name:'关闭',exact:true}).click();
  await admin.getByRole('button',{name:'使用文档',exact:true}).click();
  await admin.getByRole('button',{name:'新增文档',exact:true}).click();
  await admin.getByLabel('文档标题',{exact:true}).fill('浏览器文档');
  await admin.getByLabel('文档正文',{exact:true}).fill('这里是用户的操作教程。');
  await admin.getByRole('switch',{name:'发布给用户',exact:true}).click();
  await admin.getByRole('button',{name:'保存文档',exact:true}).click();
  await expect(admin.getByRole('dialog')).toHaveCount(0);
  await user.getByRole('button',{name:'使用文档',exact:true}).click();
  await expect(user.getByRole('button',{name:'浏览器文档',exact:true})).toBeVisible();
  await expect(user.locator('.document-body')).toHaveCount(0);
  await expect(admin.locator('.document-body')).toHaveCount(0);
  await admin.locator('.document-row').filter({hasText:'浏览器文档'}).getByRole('button',{name:'编辑',exact:true}).click();
  await expect(admin.getByLabel('文档正文',{exact:true})).toHaveValue('这里是用户的操作教程。');
  await admin.getByLabel('文档正文',{exact:true}).fill('## 操作教程\n\n**第一步** 和 <mark>第二步</mark>。');
  await admin.getByRole('button',{name:'保存文档',exact:true}).click();
  await expect(admin.getByRole('dialog')).toHaveCount(0);
  await user.getByRole('button',{name:'浏览器文档',exact:true}).click();
  await expect(user.getByRole('dialog').getByRole('heading',{name:'操作教程',exact:true})).toBeVisible();
  await expect(user.locator('.document-body strong')).toHaveText('第一步');
  await expect(user.locator('.document-body mark')).toHaveText('第二步');
  await user.screenshot({path:path.join(output,'document-reader.png'),fullPage:true});
  await user.getByRole('dialog').getByRole('button',{name:'关闭',exact:true}).click();
  await expect(user.locator('.document-body')).toHaveCount(0);
  console.log('PASS title-only documents, on-demand reader and administrator editing');
  const seedAuth=await(await admins.request.post(origin+'/api/admin/servers/'+originalNode.server_id+'/bootstrap',{headers:{Origin:origin,'X-Requested-With':'Astriva','X-CSRF-Token':identity.csrf},data:{}})).json();
  const agentHeaders={Authorization:'Bearer '+seedAuth.token};
  const wire=await(await admins.request.get(origin+'/api/agent/config',{headers:agentHeaders})).json();
  const wireNode=wire.nodes.find(n=>n.id===originalNode.id);
  const report=await admins.request.post(origin+'/api/agent/heartbeat',{headers:agentHeaders,data:{version:'0.4.0',core_version:'browser-test',revision:wire.revision,running:true,error:'',usage:[{run_id:crypto.randomUUID(),grant_id:wireNode.users[0].grant_id,node_id:wireNode.id,multiplier_bps:wireNode.multiplier_bps,upload:100000000,download:300000000}]}});
  expect(report.status()).toBe(200);
  await user.getByRole('button',{name:'流量明细',exact:true}).click();
  await expect(user.locator('.traffic-meter progress')).toHaveCount(2);
  await user.screenshot({path:path.join(output,'traffic-detail.png'),fullPage:true});
  await expect(user.getByText('本月累计计费流量',{exact:true})).toBeVisible();
  await admin.getByRole('button',{name:'站点设置',exact:true}).click();
  await admin.getByRole('tab',{name:'邮件服务',exact:true}).click();
  await expect(admin.getByLabel('测试邮件收件人',{exact:true})).toBeVisible();
  await expect(admin.getByRole('button',{name:'发送真实测试邮件',exact:true})).toBeDisabled();
  await admin.getByRole('tab',{name:'邮件模板',exact:true}).click();
  await expect(admin.getByRole('button',{name:'编辑模板',exact:true})).toHaveCount(6);
  await admin.getByRole('button',{name:'编辑模板',exact:true}).first().click();
  await admin.getByLabel('邮件主题',{exact:true}).fill('{{site}} · 验收邮件模板');
  await admin.getByRole('button',{name:'预览邮件',exact:true}).click();
  await expect(admin.getByLabel('邮件预览',{exact:true})).toContainText('验收邮件模板');
  await admin.setViewportSize({width:390,height:1000});await noOverflow(admin);
  await admin.screenshot({path:path.join(output,'mail-preview-mobile.png'),fullPage:true});
  await admin.setViewportSize({width:1440,height:1000});
  await admin.getByRole('button',{name:'保存邮件模板',exact:true}).click();
  await expect(admin.getByRole('dialog')).toHaveCount(0);
  await admin.getByRole('tab',{name:'订阅设置',exact:true}).click();
  await expect(admin.getByLabel('每月流量重置方式',{exact:true})).toHaveValue('anniversary');
  await admin.getByRole('tab',{name:'站点信息',exact:true}).click();
  await admin.getByLabel('站点图标文件',{exact:true}).setInputFiles({name:'icon.png',mimeType:'image/png',buffer:Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRZkAAAAASUVORK5CYII=','base64')});
  await admin.getByRole('button',{name:'保存外观',exact:true}).click();
  await expect(admin.locator('.site-logo').first()).toHaveAttribute('src',/^data:image\/png/);
  await admin.getByRole('button',{name:'恢复默认图标',exact:true}).click();
  await expect(admin.getByRole('button',{name:/手绘|简笔画/})).toHaveCount(0);
  await expect(admin.getByRole('heading',{name:'站点图标与外观',exact:true})).toBeVisible();
  await admin.getByRole('button',{name:'保存外观',exact:true}).click();
  await expect(admin.locator('html')).toHaveAttribute('data-theme','default');
  await admin.getByRole('button',{name:'总览',exact:true}).click();
  await expect(admin.getByRole('heading',{name:'收入概览',exact:true})).toBeVisible();
  await admin.getByLabel('流量排行日期',{exact:true}).selectOption('7d');
  await admin.screenshot({path:path.join(output,'reference-style-light.png'),fullPage:true});
  await admin.getByRole('button',{name:'切换黑夜模式',exact:true}).click();
  await expect(admin.locator('html')).toHaveAttribute('data-mode','dark');
  expect(await admin.locator('.metric').first().evaluate(e=>getComputedStyle(e).backgroundColor)).not.toBe('rgb(255, 255, 255)');
  await admin.evaluate(()=>scrollTo(0,0));
  await admin.screenshot({path:path.join(output,'reference-style-dark.png'),fullPage:true});
  await admin.getByRole('button',{name:'站点设置',exact:true}).click();
  await expect(admin.getByRole('button',{name:/清晰 · 默认|手绘 · 简笔画/})).toHaveCount(0);
  await admin.getByRole('button',{name:'保存外观',exact:true}).click();
  await expect(admin.locator('html')).toHaveAttribute('data-theme','default');
  await admin.evaluate(()=>scrollTo(0,0));
  await admin.screenshot({path:path.join(output,'default-dark.png'),fullPage:true});
  await admin.getByRole('button',{name:'切换白天模式',exact:true}).click();
  console.log('PASS node multiplier, renew flow, payment configuration, coupon, audit rules, support tickets, documents, mail templates, daily traffic, income and unified appearance, icon upload and light/dark modes');
  // Account actions operate on the explicitly selected row, with dismissible menus and confirmation dialogs.
  async function actionFor(email,label){
    await admin.goto(origin+'/admin/users');
    await admin.getByLabel('搜索用户',{exact:true}).fill(email);
    const target=admin.getByRole('row').filter({hasText:email});await expect(target).toHaveCount(1);
    await target.getByRole('button',{name:'用户操作：'+email,exact:true}).click();
    await expect(admin.getByRole('menu')).toBeVisible();
    await admin.getByRole('menuitem',{name:label,exact:true}).click();
  }
  await actionFor('created@example.test','用户设置');
  await admin.getByLabel('AFF 推荐返利比例（%）',{exact:true}).fill('12.5');
  await admin.getByRole('button',{name:'保存用户设置',exact:true}).click();await expect(admin.getByRole('dialog')).toHaveCount(0);
  await actionFor('created@example.test','用户设置');await expect(admin.getByLabel('AFF 推荐返利比例（%）',{exact:true})).toHaveValue('12.5');
  await admin.getByLabel('AFF 推荐返利比例（%）',{exact:true}).fill('');await admin.getByRole('button',{name:'保存用户设置',exact:true}).click();await expect(admin.getByRole('dialog')).toHaveCount(0);
  await admin.getByRole('button',{name:'用户操作：created@example.test',exact:true}).click();
  await admin.screenshot({path:path.join(output,'user-action-menu.png'),fullPage:true});await admin.keyboard.press('Escape');await expect(admin.getByRole('menu')).toBeHidden();
  await actionFor('created@example.test','分配订单');
  await admin.getByLabel('分配套餐',{exact:true}).selectOption({label:'浏览器测试套餐'});await admin.getByLabel('订单周期',{exact:true}).selectOption('monthly');
  await expect(admin.getByRole('button',{name:'创建待支付订单',exact:true})).toBeEnabled();await admin.screenshot({path:path.join(output,'assign-order.png'),fullPage:true});
  await admin.getByRole('button',{name:'创建待支付订单',exact:true}).click();await expect(admin).toHaveURL(/\/admin\/orders\?user_id=/);
  await expect(admin.getByRole('heading',{name:'TA的订单',exact:true})).toBeVisible();await expect(admin.locator('tbody')).toContainText('created@example.test');
  await admin.getByRole('button',{name:'人工处理',exact:true}).click();await admin.getByLabel('收款凭证 / 商户交易号',{exact:true}).fill('BROWSER-AFF-001');await admin.getByLabel('处理原因',{exact:true}).fill('隔离测试确认收款');await admin.getByRole('button',{name:'确认处理',exact:true}).click();await expect(admin.getByRole('dialog')).toHaveCount(0);await expect(admin.locator('tbody')).toContainText('已支付');
  await admins.grantPermissions(['clipboard-read','clipboard-write']);
  await actionFor('created@example.test','复制该用户订阅 URL');await expect(admin.getByLabel('该用户订阅 URL',{exact:true})).toHaveValue(/\/subscribe\/[0-9a-f]{64}$/);const beforeRotate=await admin.getByLabel('该用户订阅 URL',{exact:true}).inputValue();expect((await admins.request.get(beforeRotate)).status()).toBe(200);await admin.getByRole('dialog').getByRole('button',{name:'关闭',exact:true}).click();
  await actionFor('created@example.test','重置订阅与节点密码');await admin.getByRole('button',{name:'取消',exact:true}).click();expect((await admins.request.get(beforeRotate)).status()).toBe(200);
  await actionFor('created@example.test','重置订阅与节点密码');await admin.getByRole('button',{name:'确认重置订阅与节点密码',exact:true}).click();await expect(admin.getByRole('dialog')).toHaveCount(0);expect((await admins.request.get(beforeRotate)).status()).toBe(404);
  await actionFor('created@example.test','重置流量');await admin.getByRole('button',{name:'确认重置流量',exact:true}).click();await expect(admin.getByRole('dialog')).toHaveCount(0);await expect(admin.getByText('流量已重置，节点同步后生效。',{exact:true})).toBeVisible();
  await actionFor('created@example.test','TA的邀请');await expect(admin.getByText('暂无邀请记录。',{exact:true})).toBeVisible();await admin.getByRole('dialog').getByRole('button',{name:'关闭',exact:true}).click();
  await actionFor('created@example.test','TA的流量记录');await expect(admin.getByRole('dialog').getByLabel('查看月份',{exact:true})).toBeVisible();await noOverflow(admin);await admin.getByRole('dialog').getByRole('button',{name:'关闭',exact:true}).click();
  await actionFor('created@example.test','删除该用户');await expect(admin.getByRole('button',{name:'确认删除用户',exact:true})).toBeDisabled();await admin.getByLabel('输入用户邮箱确认删除',{exact:true}).fill('wrong@example.test');await expect(admin.getByRole('button',{name:'确认删除用户',exact:true})).toBeDisabled();await admin.getByLabel('输入用户邮箱确认删除',{exact:true}).fill('created@example.test');await admin.getByRole('button',{name:'确认删除用户',exact:true}).click();await expect(admin.getByRole('dialog')).toHaveCount(0);await expect(admin.locator('tbody tr')).toHaveCount(0);
  await admin.getByRole('button',{name:'站点设置',exact:true}).click();await admin.getByRole('tab',{name:'邀请返现',exact:true}).click();await expect(admin.getByRole('switch',{name:'仅首次返利',exact:true})).toBeVisible();await admin.getByRole('switch',{name:'仅首次返利',exact:true}).click();await admin.getByRole('button',{name:'保存配置',exact:true}).click();await expect(admin.getByText('配置已保存',{exact:true})).toBeVisible();
  console.log('PASS user action menu, AFF override/fallback, assigned order and manual fulfilment, filtered history, clipboard URL, cancelled/confirmed credential reset, quota reset and typed-email deletion');
  await user.setViewportSize({ width: 390, height: 844 });
  await noOverflow(user);
  await user.screenshot({
    path: path.join(output, "member-mobile.png"),
    fullPage: true,
  });
  await user.getByRole("button", { name: "打开导航" }).click();
  await user.getByRole("button", { name: "账户安全", exact: true }).click();
  await expect(
    user.getByRole("heading", { name: "账户安全", exact: true }),
  ).toBeVisible();
  await noOverflow(user);
  await user.getByRole("button", { name: "退出全部会话", exact: true }).click();
  await user.getByRole("button", { name: "确认退出全部" }).click();
  await expect(user.getByRole("heading", { name: "欢迎回来" })).toBeVisible();
  await noOverflow(user);
  await admin.setViewportSize({ width: 390, height: 844 });
  await noOverflow(admin);
  await admin.getByRole("button", { name: "打开导航" }).click();
  await admin.getByRole("button", { name: "用户管理", exact: true }).click();
  await expect(
    admin.getByRole("heading", { name: "用户管理", exact: true }),
  ).toBeVisible();
  await noOverflow(admin);
  await admin.screenshot({
    path: path.join(output, "users-mobile.png"),
    fullPage: true,
  });
  // Controlled provider failures exercise retry/expiry without disabling server validation.
  const captchaContext = await browser.newContext({ viewport: { width: 1440, height: 1000 } });
  const captcha = await pageFor(captchaContext);
  await captcha.route("**/api/public", async route => {
    const response = await route.fetch(), body = await response.json();
    body.security = { ...body.security, turnstile_login: true, turnstile_site_key: "fixture-site-key" };
    await route.fulfill({ response, json: body });
  });
  let loads = 0;
  await captcha.route("https://challenges.cloudflare.com/turnstile/v0/api.js?render=explicit", async route => {
    if (++loads === 1) { await route.abort(); return; }
    await route.fulfill({ contentType: "application/javascript", body: `let calls=0;window.turnstile={ready:()=>{throw Error('Async SDK must use script onload')},render:(el,o)=>{const n=++calls;el.textContent='验证夹具';window.__expire=o['expired-callback'];window.__size=o.size;setTimeout(()=>n===1?o['error-callback']('110200'):o.callback('fixture-token'),50);return String(n);},remove:()=>{}};` });
  });
  await captcha.goto(origin + "/login");
  await expect(captcha.getByText(/无法加载 Cloudflare 验证/)).toBeVisible();
  await expect(captcha.getByRole("button", { name: "登 录", exact: true })).toBeDisabled();
  await captcha.getByRole("button", { name: "重新验证", exact: true }).click();
  await expect(captcha.getByText(/当前域名未获 Cloudflare 验证授权/)).toBeVisible();
  await captcha.getByRole("button", { name: "重新验证", exact: true }).click();
  await expect(captcha.getByRole("button", { name: "登 录", exact: true })).toBeEnabled();
  await captcha.evaluate(() => window.__expire());
  await expect(captcha.getByRole("button", { name: "登 录", exact: true })).toBeDisabled();
  await captcha.getByRole("button", { name: "重新验证", exact: true }).click();
  await expect(captcha.getByRole("button", { name: "登 录", exact: true })).toBeEnabled();
  await captcha.setViewportSize({ width: 320, height: 900 });
  await expect.poll(() => captcha.evaluate(() => window.__size)).toBe("compact");
  await expect.poll(() => captcha.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await captchaContext.close();
  console.log("PASS split desktop auth / mobile / reference-inspired light/dark appearance, in-field lock icons, password confirmation, registration requires explicit login, Turnstile network/domain error retry and expired-token invalidation");
  expect(errors).toEqual([]);
  console.log(
    "PASS mobile layouts, drawer navigation, keyboard dialog close, revoke-all and no JS/CSP failures",
  );
  console.log("Artifacts:", output);
} finally {
  if (browser) await browser.close();
  server.kill("SIGTERM");
  await new Promise((r) => server.once("exit", r));
  fs.closeSync(log);
}
