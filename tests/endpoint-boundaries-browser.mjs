import fs from 'node:fs';
import {createRequire} from 'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));
const {chromium,expect}=require('@playwright/test');
const f=JSON.parse(fs.readFileSync(process.argv[2]));
if(!f.origin.startsWith('http://127.0.0.1:'))throw Error('isolated fixture required');
const browser=await chromium.launch({headless:true,args:['--no-sandbox']});
try {
 for(const width of [1440,390]) {
  const ctx=await browser.newContext({viewport:{width,height:950}}),page=await ctx.newPage(),errors=[],privateRequests=[];
  page.on('pageerror',e=>{errors.push(e.message);console.error('BROWSER',e.message);});page.on('request',r=>{if(r.url().includes('/admin-assets/'))privateRequests.push(r.url());});
  await page.goto(f.origin+'/login');await expect(page.getByLabel('邮箱地址',{exact:true})).toBeVisible();expect(privateRequests).toHaveLength(0);
  expect((await ctx.request.get(f.origin+f.asset)).status()).toBe(401);
  await page.getByLabel('邮箱地址',{exact:true}).fill(f.user);await page.getByLabel('密码',{exact:true}).fill(f.user_password);await page.getByRole('button',{name:/登 录/}).click();await page.waitForURL('**/app');
  await expect(page.getByText(/window.INJECTED=1/, {exact:false})).toBeVisible();expect(await page.evaluate(()=>window.INJECTED)).toBeUndefined();
  for(const path of ['/app/subscription','/app/plans','/app/traffic','/app/wallet','/app/invitations','/app/orders','/app/tickets','/app/documents','/app/security']) {
   await page.goto(f.origin+path);await page.waitForLoadState('networkidle');expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true);
  }
  expect(privateRequests).toHaveLength(0);expect((await ctx.request.get(f.origin+f.asset)).status()).toBe(403);
  await ctx.clearCookies();await page.goto(f.origin+'/login');await page.getByLabel('邮箱地址',{exact:true}).fill(f.email);await page.getByLabel('密码',{exact:true}).fill(f.password);await page.getByRole('button',{name:/登 录/}).click();await page.waitForURL('**/app');expect(privateRequests).toHaveLength(0);
  for(const path of ['/admin','/admin/servers','/admin/nodes','/admin/plans','/admin/orders','/admin/payments','/admin/coupons','/admin/tickets','/admin/documents','/admin/access-rules','/admin/users','/admin/audit','/admin/settings','/admin/update','/admin/recovery','/admin/security']) {
   await page.goto(f.origin+path);await page.waitForLoadState('networkidle');console.log('CHECK',width,path);await expect(page.locator('main')).toBeVisible({timeout:15000});expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true);
   await expect(page.getByText('管理界面加载失败',{exact:true})).toHaveCount(0);
  }
  expect(privateRequests.length).toBeGreaterThan(0);const response=await ctx.request.get(f.origin+f.asset);expect(response.status()).toBe(200);expect(response.headers()['cache-control']).toBe('no-store');expect(errors).toEqual([]);
  await page.screenshot({path:f.output+'/endpoint-boundaries-'+width+'.png'});await ctx.close();
 }
 console.log('PASS desktop/mobile: member pages, all administrator pages, no anonymous/member chunk fetch, authenticated chunk no-store, stored text cannot execute, no browser errors or overflow');
} finally {await browser.close();}
