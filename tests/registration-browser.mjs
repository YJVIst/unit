// Isolated backend supplied by plan_deletion.py; never use production accounts.
import fs from 'node:fs';
import {createRequire} from 'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));
const {chromium,expect}=require('@playwright/test');
const f=JSON.parse(fs.readFileSync(process.argv[2],'utf8'));
if(!f.origin.startsWith('http://127.0.0.1:')||!f.admin.endsWith('.test'))throw Error('Loopback test site required');
const browser=await chromium.launch({args:['--no-sandbox']});
const errors=[];
try {
 const admin=await browser.newContext({baseURL:f.origin});
 const auth=await admin.request.post('/api/login',{data:{email:f.admin,password:f.password},headers:{Origin:f.origin,'X-Requested-With':'Astriva'}});
 expect(auth.status()).toBe(200);const {csrf}=await auth.json();
 async function api(path,method='GET',data){const r=await admin.request.fetch('/api'+path,{method,data,headers:{Origin:f.origin,'X-Requested-With':'Astriva','X-CSRF-Token':csrf}});expect(r.status()).toBe(200);return r.json()}
 async function settings(changes){const s=await api('/admin/security-settings');await api('/admin/security-settings','PUT',{config:{...s.config,...changes},version:s.version})}
 const password='Registration-test-password-2026';
 for(const width of [1440,390,320]) {
  await settings({email_whitelist:['example.test','mail.example.test'],invite_required:false,email_verification:false,turnstile_register:false,turnstile_login:false});
  const c=await browser.newContext({baseURL:f.origin,viewport:{width,height:900}});const p=await c.newPage();p.on('pageerror',e=>errors.push(e.message));
  let submitted=0;p.on('request',r=>{if(r.url().endsWith('/api/register')&&r.method()==='POST')submitted++});
  await p.goto('/register');const submit=p.getByRole('button',{name:'创建账户',exact:true});
  await expect(p.getByLabel('邮箱后缀')).toBeVisible();
  expect(await p.getByLabel('邮箱后缀').locator('option').allTextContents()).toEqual(['@example.test','@mail.example.test']);
  await submit.click();await expect(p.getByText('请填写昵称',{exact:true})).toBeVisible();await expect(p.getByLabel('昵称',{exact:true})).toBeFocused();
  await p.getByLabel('昵称',{exact:true}).fill(' ');await submit.click();await expect(p.getByText('请填写昵称',{exact:true})).toBeVisible();
  await p.getByLabel('昵称',{exact:true}).fill('x');await submit.click();await expect(p.getByText('昵称需要 2–32 个字符',{exact:true})).toBeVisible();
  await p.getByLabel('昵称',{exact:true}).fill('注册测试');await submit.click();await expect(p.getByText('请填写邮箱地址',{exact:true})).toBeVisible();
  await p.getByLabel('邮箱地址',{exact:true}).fill('invalid@outside.test');await submit.click();await expect(p.getByText('请填写邮箱前缀，并从下拉列表选择允许的邮箱后缀',{exact:true})).toBeVisible();
  const prefix='registered'+width;
  await p.getByLabel('邮箱地址',{exact:true}).fill(prefix+'@MAIL.EXAMPLE.TEST');
  await expect(p.getByLabel('邮箱地址',{exact:true})).toHaveValue(prefix);await expect(p.getByLabel('邮箱后缀')).toHaveValue('mail.example.test');
  await submit.click();await expect(p.getByText('请填写密码',{exact:true})).toBeVisible();
  await p.getByLabel('密码',{exact:true}).fill('short');await submit.click();await expect(p.getByText('密码需要 12–128 字节，且不能包含控制字符',{exact:true})).toBeVisible();
  await p.getByLabel('密码',{exact:true}).fill(password);await submit.click();await expect(p.getByText('请再次输入密码',{exact:true})).toBeVisible();
  await p.getByLabel('确认密码',{exact:true}).fill(password+'wrong');await submit.click();await expect(p.getByText('两次输入的密码不一致',{exact:true})).toBeVisible();
  expect(submitted).toBe(0);
  await p.getByLabel('确认密码',{exact:true}).fill(password);
  expect(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true);
  await p.screenshot({path:f.output+`/register-whitelist-${width}.png`,fullPage:true});
  await submit.click();await expect(p).toHaveURL(/\/login$/);await expect(p.getByText('注册成功，请使用邮箱和密码登录。',{exact:true})).toBeVisible();expect(submitted).toBe(1);
  await expect(p.getByLabel('邮箱后缀')).toHaveCount(0);await p.getByLabel('邮箱地址',{exact:true}).fill(prefix+'@mail.example.test');await p.getByLabel('密码',{exact:true}).fill(password);await p.getByRole('button',{name:'登 录',exact:true}).click();await expect(p).toHaveURL(/\/app$/);
  await p.goto('/app/security');await expect(p.getByRole('heading',{name:'修改邮箱',exact:true})).toBeVisible();await expect(p.getByText('当前版本暂不支持修改邮箱。',{exact:true})).toHaveCount(0);
  await c.close();
 }
 console.log('PASS desktop/390px/320px registration validation, suffix-only selection, pasted full address, actual registration + login, email-change UI');
 await settings({email_verification:true,invite_required:true,smtp_host:'smtp.example.test',smtp_from:'sender@example.test'});
 const c=await browser.newContext({baseURL:f.origin,viewport:{width:390,height:844}});const p=await c.newPage();p.on('pageerror',e=>errors.push(e.message));
 await p.goto('/register');await p.getByRole('button',{name:'发送验证码',exact:true}).click();await expect(p.getByText('请填写邮箱地址',{exact:true})).toBeVisible();
 await p.getByLabel('昵称',{exact:true}).fill('必填测试');await p.getByLabel('邮箱地址',{exact:true}).fill('code-test');await p.getByLabel('密码',{exact:true}).fill(password);await p.getByLabel('确认密码',{exact:true}).fill(password);
 await p.getByRole('button',{name:'创建账户',exact:true}).click();await expect(p.getByText('请填写邀请码',{exact:true})).toBeVisible();
 await p.getByLabel('邀请码',{exact:true}).fill('required-invite');await p.getByRole('button',{name:'创建账户',exact:true}).click();await expect(p.getByText('请填写 6 位邮箱验证码',{exact:true})).toBeVisible();
 let sentEmail='';await p.route('**/api/register/email-code',async r=>{sentEmail=r.request().postDataJSON().email;await r.fulfill({json:{ok:true}})});
 await p.getByLabel('邮箱后缀').selectOption('mail.example.test');await p.getByRole('button',{name:'发送验证码',exact:true}).click();await expect(p.getByText('验证码已发送，请检查收件箱及垃圾邮件。',{exact:true})).toBeVisible();expect(sentEmail).toBe('code-test@mail.example.test');
 await p.getByLabel('邮箱验证码',{exact:true}).fill('123456');await p.getByLabel('邮箱后缀').selectOption('example.test');await expect(p.getByLabel('邮箱验证码',{exact:true})).toHaveValue('');
 await settings({email_verification:false,invite_required:false});
 await p.route('**/api/public',async r=>{const response=await r.fetch();const body=await response.json();body.security.turnstile_register=true;body.security.turnstile_site_key='1x00000000000000000000AA';await r.fulfill({response,json:body})});
 await p.route('https://challenges.cloudflare.com/**',r=>r.abort());await p.reload();
 await p.getByLabel('昵称',{exact:true}).fill('人机测试');await p.getByLabel('邮箱地址',{exact:true}).fill('captcha');await p.getByLabel('密码',{exact:true}).fill(password);await p.getByLabel('确认密码',{exact:true}).fill(password);
 await p.getByRole('button',{name:'创建账户',exact:true}).click();await expect(p.getByText('请先完成人机验证',{exact:true})).toBeVisible();await expect(p.getByRole('button',{name:'创建账户',exact:true})).toBeEnabled();
 await c.close();console.log('PASS missing invite/code/captcha gives explicit feedback; verification request uses selected suffix and resets stale codes');
 await settings({email_whitelist:[]});
 const unrestricted=await browser.newPage({baseURL:f.origin});await unrestricted.goto('/register');await expect(unrestricted.getByLabel('邮箱后缀')).toHaveCount(0);await expect(unrestricted.getByLabel('邮箱地址',{exact:true})).toHaveAttribute('type','email');await unrestricted.close();
 const page=await admin.newPage();await page.goto('/admin/plans');
 const id=(await api('/admin/plans','POST',{name:'浏览器删除套餐',description:'',price_cents:1000,duration_days:30,traffic_bytes:1024,enabled:true,prices:{monthly:1000}})).id;
 await page.reload();const card=page.locator('.plan-card').filter({has:page.getByRole('heading',{name:'浏览器删除套餐',exact:true})});await card.getByRole('button',{name:'删除套餐',exact:true}).click();await page.getByRole('button',{name:'取消',exact:true}).click();await expect(card).toBeVisible();
 await card.getByRole('button',{name:'删除套餐',exact:true}).click();await page.getByRole('button',{name:'确认操作',exact:true}).click();await expect(page.getByRole('dialog')).toHaveCount(0);await expect(card).toHaveCount(0);expect((await api('/admin/plans')).items.some(p=>p.id===id)).toBe(false);
 const bound=page.locator('.plan-card').filter({has:page.getByRole('heading',{name:'套餐 A',exact:true})});await bound.getByRole('button',{name:'删除套餐',exact:true}).click();await page.getByRole('button',{name:'确认操作',exact:true}).click();await expect(page.getByRole('dialog').getByRole('alert')).toContainText('绑定节点');await page.getByRole('button',{name:'取消',exact:true}).click();
 await page.goto('/admin');await expect(page.locator('.rank-card').first().locator('.rank-row')).toHaveCount(0);
 await page.screenshot({path:f.output+'/admin-rank-empty.png',fullPage:true});
 expect(errors).toEqual([]);console.log('PASS unrestricted email input, plan-delete confirmation/cancellation/error/success and no padded ranking rows');
} finally {await browser.close()}
