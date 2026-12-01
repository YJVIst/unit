import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));
const {chromium,expect}=require('@playwright/test');
const f=JSON.parse(fs.readFileSync(process.argv[2],'utf8'));
if(!f.origin.startsWith('http://127.0.0.1:'))throw Error('Isolated loopback fixture only');
const b=await chromium.launch({headless:true,args:['--no-sandbox']});
try {
 for(const width of [1440,390]) {
  const c=await b.newContext({viewport:{width,height:1000}}),p=await c.newPage();const errors=[];p.on('pageerror',e=>errors.push(e.message));
  await p.goto(f.origin+'/login');await p.getByLabel('邮箱地址',{exact:true}).fill(f.email);await p.getByLabel('密码',{exact:true}).fill(f.password);await p.getByRole('button',{name:/登 录/}).click();await p.waitForURL('**/app');
  await p.goto(f.origin+'/admin/servers');
  await p.getByLabel('搜索服务器',{exact:true}).fill('Current');
  await p.getByRole('button',{name:'检查更新',exact:true}).click();
  await expect(p.getByText('Agent 与内核已是最新版本',{exact:true})).toBeVisible();
  await expect(p.getByRole('button',{name:'确认更新被控'})).toHaveCount(0);
  await p.getByRole('button',{name:'关闭',exact:true}).click();
  await p.getByRole('button',{name:'一键更新全部服务器',exact:true}).click();
  await expect(p.getByRole('button',{name:'确认并检查全部服务器'})).toBeDisabled();
  await p.getByLabel('当前管理员密码',{exact:true}).fill('wrong-password');
  await p.getByRole('button',{name:'确认并检查全部服务器'}).click();await expect(p.getByText('管理员密码错误',{exact:true})).toBeVisible();
  await p.getByLabel('当前管理员密码',{exact:true}).fill(f.password);await p.getByRole('button',{name:'确认并检查全部服务器'}).click();
  await expect(p.getByLabel('当前管理员密码',{exact:true})).toHaveValue('');
  await expect(p.getByText(/批次结果/)).toBeVisible();
  await p.getByRole('dialog').getByRole('combobox',{name:'每页显示数量'}).selectOption('50');
  await expect(p.getByRole('dialog').locator('tbody tr')).toHaveCount(50);
  await p.getByRole('dialog').getByRole('button',{name:'下一页',exact:true}).click();
  await expect(p.getByRole('dialog').getByText(/2 \/ /)).toBeVisible();
  expect(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true);
  const box=await p.getByRole('dialog').boundingBox();expect(box.x).toBeGreaterThanOrEqual(0);expect(box.x+box.width).toBeLessThanOrEqual(width+1);
  await p.screenshot({path:path.join(f.output,`node-updates-${width}.png`)});
  await p.getByRole('button',{name:'关闭',exact:true}).click();await p.getByRole('button',{name:'一键更新全部服务器',exact:true}).click();
  await expect(p.getByText(/批次结果/)).toBeVisible();expect(errors).toEqual([]);await c.close();
 }
 console.log('PASS desktop/mobile component-only check, bulk password validation, retained results and pagination');
} finally {await b.close();}
