import fs from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(new URL("../web/package.json", import.meta.url));
const { chromium, expect } = require("@playwright/test");
const fixture = JSON.parse(fs.readFileSync(process.argv[2], "utf8"));
if (new URL(fixture.origin).hostname !== "127.0.0.1" || !fixture.user.endsWith(".test"))
  throw Error("Local isolated ticket fixture required");

const browser = await chromium.launch({ executablePath: process.env.ASTRIVA_TEST_CHROMIUM_EXECUTABLE, args: ["--no-sandbox"] });
const errors = [];
async function open(role, width) {
  const context = await browser.newContext({
    baseURL: fixture.origin,
    viewport: { width, height: 850 },
  });
  const response = await context.request.post("/api/login", {
    data: { email: fixture[role], password: fixture.password },
    headers: { Origin: fixture.origin, "X-Requested-With": "Astriva" },
  });
  expect(response.status()).toBe(200);
  const page = await context.newPage();
  page.on("pageerror", (e) => errors.push(e.message));
  return page;
}

async function noOverflow(page) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1)).toBe(true);
  const dialog = page.locator("dialog");
  expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
}

try {
  const user = await open("user", 320);
  await user.goto("/app/tickets");
  await user.getByRole("button", { name: "新建工单", exact: true }).click();
  const form = user.locator("dialog form");
  await form.getByLabel("工单主题").fill("图片与表情浏览器验收");
  const content = form.getByLabel("工单内容");
  await content.fill("前后<b>文字</b>");
  await content.evaluate((el) => el.setSelectionRange(1, 1));
  await form.getByRole("button", { name: "表情", exact: true }).click();
  await form.getByRole("button", { name: "感谢", exact: true }).click();
  await expect(content).toHaveValue("前🙏后<b>文字</b>");

  const file = form.getByLabel("选择工单图片");
  await file.setInputFiles({ name: "test.png", mimeType: "image/png", buffer: Buffer.from("invalid") });
  await expect(form.getByRole("alert")).toContainText("请选择 PNG");
  const image = await user.evaluate(() => {
    const canvas = document.createElement("canvas");
    canvas.width = 8;
    canvas.height = 5;
    canvas.getContext("2d").fillRect(0, 0, 6, 4);
    return canvas.toDataURL("image/png").split(",")[1];
  });
  const png = { name: "picture.png", mimeType: "image/png", buffer: Buffer.from(image, "base64") };
  await file.setInputFiles(png);
  await expect(form.getByAltText("待发送图片预览")).toBeVisible();
  await form.getByRole("button", { name: "移除图片" }).click();
  await expect(form.getByAltText("待发送图片预览")).toHaveCount(0);
  // Exercise the screenshot-paste path without relying on the operating system clipboard.
  await content.evaluate((el, encoded) => {
    const bytes = Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0));
    const transfer = new DataTransfer();
    transfer.items.add(new File([bytes], "pasted.png", { type: "image/png" }));
    el.dispatchEvent(new ClipboardEvent("paste", { clipboardData: transfer, bubbles: true, cancelable: true }));
  }, image);
  await expect(form.getByAltText("待发送图片预览")).toBeVisible();
  await noOverflow(user);

  const response = user.waitForResponse((r) => r.url().endsWith("/api/tickets/0") && r.request().method() === "POST");
  await form.getByRole("button", { name: "发送工单", exact: true }).click();
  const created = await response;
  expect(created.status()).toBe(200);
  const { id } = await created.json();
  const thread = user.getByRole("log", { name: "工单对话" });
  await expect(thread.getByText("前🙏后<b>文字</b>", { exact: true })).toBeVisible();
  await expect(thread.locator("b")).toHaveCount(0);
  await expect.poll(() => thread.getByAltText("工单图片").evaluate((img) => img.naturalWidth)).toBe(8);

  const staff = await open("support", 390);
  await staff.goto("/support/tickets?ticket=" + id);
  const staffThread = staff.getByRole("log", { name: "工单对话" });
  await expect.poll(() => staffThread.getByAltText("工单图片").evaluate((img) => img.naturalHeight)).toBe(5);
  const staffForm = staff.locator("dialog form");
  await staffForm.getByLabel("选择工单图片").setInputFiles(png);
  await expect(staffForm.getByAltText("待发送图片预览")).toBeVisible();
  await staffForm.getByRole("button", { name: "发送回复" }).click();
  await expect(staffThread.getByAltText("工单图片")).toHaveCount(2);
  await expect(staff.getByText(/连续 72 小时/)).toBeVisible();
  await expect(staffForm.getByAltText("待发送图片预览")).toHaveCount(0);
  await noOverflow(staff);

  const admin = await open("admin", 1440);
  await admin.goto("/admin/tickets?ticket=" + id);
  const adminThread = admin.getByRole("log", { name: "工单对话" });
  await expect(adminThread.getByAltText("工单图片")).toHaveCount(2);
  const adminForm = admin.locator("dialog form");
  await adminForm.getByRole("button", { name: "表情", exact: true }).click();
  await adminForm.getByRole("button", { name: "已解决" }).click();
  await adminForm.getByRole("button", { name: "发送回复" }).click();
  await expect(adminThread.getByText("✅", { exact: true })).toBeVisible();
  await noOverflow(admin);
  await user.reload();
  await user.goto("/app/tickets?ticket=" + id);
  await expect(thread.getByAltText("工单图片")).toHaveCount(2);
  await expect(thread.getByText("✅", { exact: true })).toBeVisible();
  await expect(user.getByText(/连续 72 小时/)).toBeVisible();
  await noOverflow(user);
  expect(errors).toEqual([]);
  console.log("PASS authenticated three-role ticket UI at 320/390/1440px: emoji insertion, file selection, remove and paste, image-only reply, text escaping, persisted image display, 72-hour notice");
} finally {
  await browser.close();
}
