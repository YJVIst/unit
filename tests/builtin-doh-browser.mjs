import fs from 'node:fs';
import {createRequire} from 'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));
const {chromium,expect}=require('@playwright/test');
const f=JSON.parse(fs.readFileSync(process.argv[2]));
if(!f.origin.startsWith('http://127.0.0.1:'))throw Error('Isolated loopback test only');
const browser=await chromium.launch({args:['--no-sandbox']});
try{
 const context=await browser.newContext({baseURL:f.origin,viewport:{width:1440,height:1050}});
 const login=await context.request.post('/api/login',{data:{email:f.admin_email,password:f.admin_password},headers:{Origin:f.origin,'X-Requested-With':'Astriva'}});expect(login.status()).toBe(200);
 const p=await context.newPage(),errors=[];p.on('pageerror',e=>errors.push(e.message));
 await p.goto('/admin/settings');await p.getByRole('tab',{name:'私有 DoH',exact:true}).click();
 const box=p.locator('.builtin-doh-settings');await expect(box.getByRole('switch')).toHaveAttribute('aria-checked','true');
 await box.getByRole('switch').click();await box.getByRole('button',{name:'保存开关',exact:true}).click();await expect(p.locator('.nav-extra')).toHaveCount(0);
 await box.getByRole('switch').click();await box.getByRole('button',{name:'保存开关',exact:true}).click();await expect(p.locator('.nav-extra')).toBeVisible();
 expect(await p.locator('.nav-extra').evaluate(el=>parseFloat(getComputedStyle(el).borderTopWidth)>0)).toBe(true);
 await p.getByRole('button',{name:'DNS 供应商',exact:true}).click();await expect(p.getByRole('heading',{name:'DNS 供应商',exact:true})).toBeVisible();
 await expect(p.getByLabel('Cloudflare API 令牌')).toHaveValue('');await expect(p.getByLabel('Cloudflare API 令牌')).toHaveAttribute('type','password');
 await expect(p.getByLabel('主域名')).toBeEnabled();expect(await p.getByLabel('主域名').locator('option').count()).toBe(52);
 // Pasting a token automatically loads domains; no extra validate click required.
 await p.getByLabel('Cloudflare API 令牌').fill(f.token);
 await expect(p.getByLabel('主域名')).toHaveValue('');await expect(p.getByLabel('主域名')).toBeEnabled();
 await p.getByLabel('主域名').selectOption('00000000000000000000000000000002');await p.getByLabel('DoH 主机名').fill('private.doh');
 await p.getByRole('switch',{name:'启用 Cloudflare 代理',exact:true}).click();
 await p.getByRole('button',{name:'保存配置',exact:true}).click();await expect(p.getByText('配置已保存，请继续完成服务接入。',{exact:true})).toBeVisible();await expect(p.getByLabel('Cloudflare API 令牌')).toHaveValue('');
 let saved=await (await context.request.get('/api/admin/doh')).json();expect(saved.domain).toBe('private.doh.zone2.example.test');expect(saved.proxied).toBe(true);expect(saved.resolver_ready).toBe(false);expect(JSON.stringify(saved)).not.toContain(f.token);
 for(const width of [1440,390,320]){
  await p.setViewportSize({width,height:1000});await p.reload();await expect(p.getByLabel('DoH 主机名')).toHaveValue('private.doh');await expect(p.getByLabel('主域名')).toHaveValue('00000000000000000000000000000002');
  expect(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true);await p.screenshot({path:f.output+'/doh-provider-'+width+'.png',fullPage:true});
 }
 // A changed draft token must not reuse the previous list/selected zone.
 await p.getByLabel('Cloudflare API 令牌').fill('bad-token-for-browser-verification');await expect(p.getByText('Cloudflare 令牌无效、已过期或缺少域名读取权限',{exact:true})).toBeVisible();await expect(p.getByRole('button',{name:'保存配置',exact:true})).toBeDisabled();
 saved=await (await context.request.get('/api/admin/doh')).json();expect(saved.domain).toBe('private.doh.zone2.example.test');
 await p.getByRole('button',{name:'重新读取配置',exact:true}).click();await expect(p.getByLabel('Cloudflare API 令牌')).toHaveValue('');await expect(p.getByLabel('主域名')).toHaveValue('00000000000000000000000000000002');
 await p.getByRole('button',{name:'打开导航',exact:true}).click();await expect(p.getByRole('navigation',{name:'DoH 功能'})).toBeVisible();await p.screenshot({path:f.output+'/doh-menu-mobile.png',fullPage:true});
 expect(errors).toEqual([]);await context.close();console.log('PASS browser: toggle adds/removes divided menu, automatic discovery, save/reload, secret redaction, invalid-token isolation, 1440/390/320px layouts and mobile navigation');
}finally{await browser.close()}
