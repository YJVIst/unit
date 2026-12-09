import fs from 'node:fs';
import {createRequire} from 'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));
const {chromium,expect}=require('@playwright/test');
const f=JSON.parse(fs.readFileSync(process.argv[2],'utf8'));
if(!f.origin.startsWith('http://127.0.0.1:')||!f.support.endsWith('.test'))throw Error('Isolated test site required');
const browser=await chromium.launch({executablePath:process.env.ASTRIVA_TEST_CHROMIUM_EXECUTABLE,args:['--no-sandbox']});const errors=[];
async function login(c,email){const r=await c.request.post(f.origin+'/api/login',{data:{email,password:f.password},headers:{Origin:f.origin,'X-Requested-With':'Astriva'}});expect(r.status()).toBe(200);return (await r.json()).csrf}
async function noOverflow(p){expect(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true)}
try {
 const admin=await browser.newContext({baseURL:f.origin});const ac=await login(admin,f.admin);
 async function adminApi(path,method='GET',data){const r=await admin.request.fetch('/api'+path,{method,data,headers:{Origin:f.origin,'X-Requested-With':'Astriva','X-CSRF-Token':ac}});expect(r.status()).toBe(200);return r.json()}
 const p=await admin.newPage();p.on('pageerror',e=>errors.push(e.message));await p.goto('/admin/settings');await p.getByRole('tab',{name:'注册要求',exact:true}).click();
 const toggle=p.getByRole('switch',{name:'邀请码可循环使用',exact:true});await expect(toggle).toHaveAttribute('aria-checked','true');await toggle.click();await p.getByRole('button',{name:'保存配置',exact:true}).click();await expect(p.getByText('配置已保存',{exact:true})).toBeVisible();expect((await adminApi('/admin/security-settings')).config.invite_reusable).toBe(false);
 await p.reload();await p.getByRole('tab',{name:'注册要求',exact:true}).click();await expect(toggle).toHaveAttribute('aria-checked','false');await toggle.click();await p.getByRole('button',{name:'保存配置',exact:true}).click();await expect(p.getByText('配置已保存',{exact:true})).toBeVisible();
 await p.goto('/admin/users');await p.getByLabel('搜索用户',{exact:true}).fill(f.support);await p.waitForTimeout(500);
 const row=p.locator('tr').filter({hasText:f.support});await expect(row).toHaveCount(1);await row.getByRole('button').last().click();await p.getByRole('menuitem',{name:'用户设置',exact:true}).click();await expect(p.getByRole('switch',{name:'客服权限',exact:true})).toHaveAttribute('aria-checked','true');await expect(p.getByRole('switch',{name:'管理员权限',exact:true})).toHaveAttribute('aria-checked','false');
 await p.getByRole('switch',{name:'管理员权限',exact:true}).click();await expect(p.getByRole('switch',{name:'客服权限',exact:true})).toHaveAttribute('aria-checked','false');await p.getByRole('switch',{name:'客服权限',exact:true}).click();await expect(p.getByRole('switch',{name:'管理员权限',exact:true})).toHaveAttribute('aria-checked','false');await p.getByRole('button',{name:'取消',exact:true}).click();
 await p.screenshot({path:f.root+'/admin-support-role.png',fullPage:true});
 const {url:subscription}=await adminApi('/admin/users/'+f.user_id+'/subscription');
 const token=subscription.split('/').pop();const visited=[];
 async function verifyLookup(page,scope,input,submit){
  page.on('request',r=>visited.push(r.url()));
  const done=page.waitForResponse(r=>r.url().includes('/api/'+scope+'/users/search') && r.request().method()==='POST' && r.request().postDataJSON()?.q===subscription);
  await input.fill(subscription);if(submit)await submit.click();
  const response=await done;expect(response.status()).toBe(200);
  expect((await response.json()).items.map(u=>u.id)).toEqual([f.user_id]);
  expect(visited.some(url=>url.includes(token))).toBe(false);
 }
 await verifyLookup(p,'admin',p.getByLabel('搜索用户',{exact:true}));await expect(p.locator('tr').filter({hasText:f.user})).toHaveCount(1);
 const user=await browser.newContext({baseURL:f.origin});const uc=await login(user,f.user);
 async function customerTicket(label){const r=await user.request.post('/api/tickets/0',{data:{subject:label,body:'浏览器工单内容 <script>unsafe()</script>',priority:2},headers:{Origin:f.origin,'X-Requested-With':'Astriva','X-CSRF-Token':uc}});expect(r.status()).toBe(200);return (await r.json()).id}
 for(const width of [1440,390,320]) {
  const c=await browser.newContext({baseURL:f.origin,viewport:{width,height:900}});await login(c,f.support);const page=await c.newPage();page.on('pageerror',e=>errors.push(e.message));const adminChunks=[];page.on('request',r=>{if(r.url().includes('/admin-assets/'))adminChunks.push(r.url())});
  await page.goto('/app');await page.getByRole('button',{name:'客服后台',exact:true}).click();await expect(page).toHaveURL(/\/support$/);await expect(page.getByRole('heading',{name:'客服工作台',exact:true})).toBeVisible();await noOverflow(page);
  await page.goto('/support/users');await verifyLookup(page,'support',page.getByLabel('搜索用户名、邮箱或订阅链接'),page.getByRole('button',{name:'搜索',exact:true}));const userRow=page.locator('tr').filter({hasText:f.user});await expect(userRow).toHaveCount(1);await userRow.getByRole('button',{name:'查看',exact:true}).click();await expect(page.getByRole('heading',{name:'用户资料',exact:true})).toBeVisible();await expect(page.getByText(f.user,{exact:true}).last()).toBeVisible();await noOverflow(page);await page.screenshot({path:f.root+`/support-user-${width}.png`,fullPage:true});
  const tid=await customerTicket('客服浏览器测试 '+width);await page.goto('/support/tickets?ticket='+tid);await expect(page.getByRole('heading',{name:'工单 #'+tid,exact:true})).toBeVisible();const form=page.locator('dialog form');await form.locator('textarea').fill('客服已收到 '+width+' <script>safe</script>');await form.locator('button[type=submit],button:not([type])').last().click();await expect(page.getByText('客服已收到 '+width+' <script>safe</script>',{exact:true})).toBeVisible();await noOverflow(page);await page.screenshot({path:f.root+`/support-ticket-${width}.png`,fullPage:true});expect(adminChunks).toEqual([]);
  const r=await c.request.get('/api/admin/users');expect(r.status()).toBe(403);await c.close();
 }
 const inv=await browser.newContext({baseURL:f.origin});await login(inv,'owner@example.test');const ip=await inv.newPage();await ip.goto('/app/invitations');await expect(ip.getByText('可循环使用',{exact:true}).first()).toBeVisible();await noOverflow(ip);
 expect(errors).toEqual([]);await admin.close();await user.close();await inv.close();console.log('PASS admin invite switch and mutually exclusive roles; support desktop/390px/320px routing, user search/details, ticket replies, no admin bundle or overflow');
} catch(e) { for(const [i,c] of browser.contexts().entries()) for(const [j,p] of c.pages().entries()) await p.screenshot({path:f.root+`/failure-${i}-${j}.png`,fullPage:true}).catch(()=>{}); throw e; } finally {await browser.close()}
