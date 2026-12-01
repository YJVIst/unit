import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));
const {chromium,expect}=require('@playwright/test');
const f=JSON.parse(fs.readFileSync(process.argv[2],'utf8'));
if(!f.origin.startsWith('http://127.0.0.1:'))throw Error('Isolated loopback fixture only');
const browser=await chromium.launch({headless:true,args:['--no-sandbox']});
try {
 for(const width of [1440,390]) {
  const context=await browser.newContext({viewport:{width,height:1000}}),page=await context.newPage();
  const errors=[];page.on('pageerror',e=>errors.push(e.message));
  await page.goto(f.origin+'/login');
  await page.getByLabel('邮箱地址',{exact:true}).fill(f.email);
  await page.getByLabel('密码',{exact:true}).fill(f.password);
  await page.getByRole('button',{name:/登 录/}).click();
  await page.waitForURL('**/app');await page.goto(f.origin+'/admin');
  for(const title of ['当前邮件队列','当前总节点数','当前服务队列'])await expect(page.getByText(title,{exact:true})).toBeVisible();
  if(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth+1))throw Error('Dashboard overflow');
  await page.screenshot({path:path.join(f.output,`audit-overview-${width}.png`),fullPage:true});
  await page.goto(f.origin+'/admin/orders?status=review');
  await expect(page.getByRole('combobox').first()).toHaveValue('review');
  await page.getByRole('button',{name:'处理退款',exact:true}).first().click();
  await expect(page.getByRole('heading',{name:'确认已完成外部退款'})).toBeVisible();
  await expect(page.getByRole('button',{name:'确认已退款并记录'})).toBeDisabled();
  await page.getByLabel('退款凭证 / 商户退款流水号').fill('fixture-refund-reference');
  await expect(page.getByRole('button',{name:'确认已退款并记录'})).toBeEnabled();
  await page.screenshot({path:path.join(f.output,`audit-refund-${width}.png`),fullPage:true});
  if(errors.length)throw Error(errors.join('\n'));
  await context.close();
 }
 console.log('PASS desktop/mobile dashboard cards and review/refund interaction without layout overflow or script errors');
} finally {await browser.close();}
