// Runs against a local controller. Only public configuration and test SDK responses are mocked.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
const require = createRequire(new URL("../web/package.json", import.meta.url));
const { chromium, webkit, expect } = require("@playwright/test");
const origin = process.env.ASTRIVA_BROWSER_ORIGIN || "http://127.0.0.1:18221";
assert.equal(new URL(origin).hostname, "127.0.0.1");
const real = process.env.ASTRIVA_REAL_RECAPTCHA === "1";
const engine =
  process.env.ASTRIVA_BROWSER_ENGINE === "webkit" ? webkit : chromium;
const browser = await engine.launch();
const mock = `
  window.requests = [];
  window.grecaptcha = {
    render(el, options) {
      window.widget = options;
      const frame = document.createElement('iframe');
      frame.width = options.size === 'normal' ? '304' : '164';
      frame.height = options.size === 'normal' ? '78' : '144';
      frame.frameBorder = '0';
      el.append(frame);
      return 0;
    },
    reset() {},
    async execute(id, {action}) {
      const token = action + '-' + (window.requests.length + 1);
      window.requests.push(token);
      return token;
    }
  };
  window.astrivaRecaptchaReady();
`;
try {
  for (const provider of real
    ? ["recaptcha_v2"]
    : ["recaptcha_v2", "recaptcha_v3"]) {
    for (const width of [320, 390, 1440]) {
      const context = await browser.newContext({
        baseURL: origin,
        viewport: { width, height: 820 },
        isMobile: width < 500,
        hasTouch: width < 500,
      });
      const page = await context.newPage();
      const errors = [];
      page.on("pageerror", (error) => errors.push(error.message));
      await page.route("**/api/public", async (route) => {
        const response = await route.fetch();
        const data = await response.json();
        Object.assign(data, { registration_open: true });
        Object.assign(data.security, {
          captcha_provider: provider,
          captcha_site_key: real
            ? "6LeIxAcTAAAAAJcZVRqyHh71UMIEGNQ_MXjiZKhI"
            : "test-key",
          image_captcha_enabled: false,
          email_whitelist: [],
          email_login: true,
          password_recovery: true,
          email_verification: true,
          invite_required: false,
          turnstile_login: true,
          turnstile_recovery: true,
          turnstile_register: true,
        });
        await route.fulfill({ response, json: data });
      });
      let failLoad = false;
      if (!real)
        await page.route("https://www.google.com/recaptcha/api.js*", (route) =>
          failLoad
            ? route.abort()
            : route.fulfill({
                contentType: "application/javascript",
                body: mock,
              }),
        );
      for (const [path, action] of [
        ["/login", "login"],
        ["/register", "register"],
        ["/forgot-password", "password_reset"],
      ]) {
        await page.goto(path);
        const overflow = () =>
          page.evaluate(
            () => document.documentElement.scrollWidth > innerWidth,
          );
        if (provider === "recaptcha_v2") {
          const frame = page.locator(".recaptcha-checkbox iframe").first();
          await expect(frame).toBeVisible({ timeout: 30000 });
          if (real)
            await expect(
              frame.contentFrame().getByRole("checkbox"),
            ).toBeVisible({ timeout: 30000 });
          const bounds = await frame.boundingBox();
          assert(
            bounds && bounds.x >= -1 && bounds.x + bounds.width <= width + 1,
          );
          if (!real) {
            await page.evaluate(() => window.widget.callback("checked"));
            await page.evaluate(() => window.widget["expired-callback"]());
            await expect(
              page.getByText("验证已过期，请重新验证。"),
            ).toBeVisible();
            if (path === "/login")
              await expect(
                page.locator("form button.primary").last(),
              ).toBeDisabled();
            await page.getByRole("button", { name: "重新验证" }).click();
            await expect(frame).toBeVisible();
          }
        } else {
          await expect(page.getByText(/本网站受 reCAPTCHA 保护/)).toBeVisible();
          await expect
            .poll(() => page.evaluate(() => typeof window.widget))
            .toBe("object");
          assert.equal(await page.evaluate(() => window.requests.length), 0);
          await page.locator("input[type=email]").fill("user@example.test");
          if (path === "/login")
            await page.locator("input[type=password]").fill("fixture-password");
          const endpoint =
            path === "/login"
              ? "/api/login"
              : path === "/register"
                ? "/api/register/email-code"
                : "/api/password-reset/request";
          const bodies = [];
          await page.route("**" + endpoint, async (route) => {
            bodies.push(route.request().postDataJSON());
            await route.fulfill({
              status: 400,
              json: { error: "测试请求已处理" },
            });
          });
          const button =
            path === "/login"
              ? page.locator("form button.primary").last()
              : page.getByRole("button", { name: "发送验证码" });
          for (let i = 1; i <= 2; i++) {
            await button.click();
            await expect.poll(() => bodies.length).toBe(i);
            assert.equal(bodies[i - 1].turnstile_token, action + "-" + i);
            await expect(page.getByText("测试请求已处理")).toBeVisible();
          }
          if (path === "/login") {
            await page.getByRole("button", { name: "邮箱验证码登录" }).click();
          } else {
            if (path === "/register")
              await page.getByLabel("昵称", { exact: true }).fill("注册测试");
            for (const input of await page
              .locator("input[type=password]")
              .all())
              await input.fill("fixture-password-147");
          }
          const submitted = [];
          const submitPath =
            path === "/login"
              ? "/api/login/email/confirm"
              : path === "/register"
                ? "/api/register"
                : "/api/password-reset/confirm";
          const capture = async (route) => {
            submitted.push(route.request().postDataJSON().turnstile_token);
            await route.fulfill({
              status: 400,
              json: { error: "测试请求已处理" },
            });
          };
          if (path === "/login") {
            await page.route("**/api/login/email/request", capture);
            await page.getByRole("button", { name: "发送验证码" }).click();
            await expect.poll(() => submitted.length).toBe(1);
          }
          await page.route("**" + submitPath, capture);
          await page.getByLabel("邮箱验证码", { exact: true }).fill("123456");
          await page.locator("form button.primary").last().click();
          await expect
            .poll(() => submitted.length)
            .toBe(path === "/login" ? 2 : 1);
          assert.deepEqual(
            submitted,
            path === "/login"
              ? [action + "-3", action + "-4"]
              : [action + "-3"],
          );
        }
        assert.equal(await overflow(), false);
      }
      if (!real && provider === "recaptcha_v2") {
        failLoad = true;
        await page.goto("/login");
        await expect(page.getByText(/无法加载 Google 人机验证/)).toBeVisible();
        failLoad = false;
        await page.getByRole("button", { name: "重新验证" }).click();
        await expect(page.locator(".recaptcha-checkbox iframe")).toBeVisible();
      }
      assert.deepEqual(errors, []);
      console.log(
        provider,
        width,
        real ? "Google test widget" : "fixture",
        "PASS",
      );
      await context.close();
    }
  }
} finally {
  await browser.close();
}
