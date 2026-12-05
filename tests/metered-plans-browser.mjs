import assert from "node:assert/strict";
import { createRequire } from "node:module";
const require = createRequire(new URL("../web/package.json", import.meta.url));
const { chromium, expect } = require("@playwright/test");
const origin = process.env.ASTRIVA_ORIGIN;
assert.equal(new URL(origin).hostname, "127.0.0.1");
const browser = await chromium.launch();
const errors = [];
async function pageFor(email, password, width) {
  const ctx = await browser.newContext({ baseURL: origin, viewport: { width, height: 900 } });
  const response = await ctx.request.post("/api/login", {
    data: { email, password }, headers: { Origin: origin, "X-Requested-With": "Astriva" }
  });
  assert.equal(response.status(), 200);
  const page = await ctx.newPage();
  page.on("pageerror", error => errors.push(error.message));
  return page;
}
async function checkLowBalance() {
  const page = await pageFor("usage@example.test", process.env.METERED_TEST_BUYER, 1280);
  await page.goto("/app/wallet");
  const wallet = page.locator(".wallet-hero");
  for (const width of [1280, 320]) {
    await page.setViewportSize({ width, height: 900 });
    await expect(wallet.locator("strong")).toHaveText("¥0.18");
    await expect(wallet.getByText(/待结流量费.*0\.12/)).toBeVisible();
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1));
  }
  console.log("PASS desktop and mobile displays for 18 cents available and 12 cents pending");
}
async function checkPlans() {
  const admin = await pageFor("admin@example.test", process.env.METERED_TEST_ADMIN, 1280);
  await admin.goto("/admin/plans");
  await admin.getByRole("button", { name: "创建套餐", exact: true }).click();
  const dialog = admin.getByRole("dialog");
  await dialog.getByLabel("套餐名称").fill("浏览器按量套餐");
  await dialog.getByLabel("计费方式").selectOption("usage");
  await expect(dialog.getByText("周期价格", {exact:true})).toHaveCount(0);
  await dialog.getByLabel("每 GB 单价（元）").fill("0.35");
  await dialog.getByLabel("最低开通及恢复余额（元）").fill("3.00");
  await admin.setViewportSize({width:320,height:860});
  assert(await dialog.evaluate(el => el.scrollWidth<=el.clientWidth+1));
  await dialog.getByRole("button", { name:/保存|创建套餐/ }).last().click();
  await expect(admin.locator(".plan-card").filter({hasText:"浏览器按量套餐"})).toContainText("0.35");
  const user = await pageFor("usage@example.test", process.env.METERED_TEST_BUYER, 390);
  await user.goto("/app/plans");
  const card = user.locator(".plan-card").filter({hasText:"浏览器按量套餐"});
  await card.getByRole("button",{name:"选择套餐"}).click();
  await expect(user.getByRole("dialog")).toContainText("¥3.00");
  await user.getByRole("button",{name:"确认开通"}).click();
  await expect(card.getByRole("button",{name:"当前套餐"})).toBeDisabled();
  await user.goto("/app/subscription");
  await expect(user.getByRole("heading",{name:"浏览器按量套餐"})).toBeVisible();
  await expect(user.getByRole("button",{name:"重置流量",exact:true})).toHaveCount(0);
  assert(await user.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1));
  await user.getByRole("button",{name:"停止按量套餐"}).click();
  await user.getByRole("button",{name:"确认停止"}).click();
  await expect(user.getByRole("heading",{name:"尚未开通套餐"})).toBeVisible();
  assert.deepEqual(errors,[]);
  console.log("PASS desktop and mobile plan form, metered purchase, subscription display, manual stop");
}
try {
  if (process.argv[2] === "low-balance") await checkLowBalance();
  else await checkPlans();
  assert.deepEqual(errors, []);
} finally {
  await browser.close();
}
