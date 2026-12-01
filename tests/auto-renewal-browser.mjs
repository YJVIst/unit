import fs from 'node:fs';
import {createRequire} from 'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));const {chromium,expect}=require('@playwright/test');
const f=JSON.parse(fs.readFileSync(process.argv[2],'utf8'));if(!f.origin.startsWith('http://127.0.0.1:'))throw Error('Local fixture only');
const browser=await chromium.launch({args:['--no-sandbox']});const errors=[];
try {
 const context=await browser.newContext({baseURL:f.origin});const login=await context.request.post('/api/login',{data:{email:f.user,password:f.password},headers:{Origin:f.origin,'X-Requested-With':'Astriva'}});expect(login.status()).toBe(200);
 const page=await context.newPage();page.on('pageerror',e=>errors.push(e.message));
 for(const width of [1440,390,320]) {
  await page.setViewportSize({width,height:1000});await page.goto('/app/security');const card=page.getByRole('region',{name:'自动续费设置'});await expect(card).toBeVisible();await expect(card.getByRole('switch',{name:'启用自动余额续费'})).toHaveAttribute('aria-checked','false');await expect(card).toContainText('余额还差 ¥5.00');expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true);await card.scrollIntoViewIfNeeded();await page.screenshot({path:f.output+`/auto-renewal-security-${width}.png`,fullPage:true});
 }
 const card=page.getByRole('region',{name:'自动续费设置'});await card.getByRole('combobox').selectOption('quarterly');await expect(card).toContainText('余额还差 ¥20.00');await card.getByRole('switch',{name:'启用自动余额续费'}).click();await card.getByRole('button',{name:'保存自动续费设置',exact:true}).click();await expect(card.getByText('自动续费已开启',{exact:true})).toBeVisible();await page.reload();await expect(card.getByRole('switch')).toHaveAttribute('aria-checked','true');await expect(card.getByRole('combobox')).toHaveValue('quarterly');await expect(card.getByRole('link',{name:'充值余额'})).toHaveAttribute('href','/app/wallet');await card.getByRole('switch').click();await card.getByRole('button',{name:'保存自动续费设置',exact:true}).click();await expect(card.getByText('自动续费已关闭',{exact:true})).toBeVisible();await page.reload();await expect(card.getByRole('switch')).toHaveAttribute('aria-checked','false');expect(errors).toEqual([]);
 console.log('PASS automatic renewal desktop/390/320px layout, cycle-price preview, shortfall/topup interaction, enable/disable persistence and no browser errors');
} finally {await browser.close()}
