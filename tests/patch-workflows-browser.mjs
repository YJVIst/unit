import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));
const {chromium,expect}=require('@playwright/test');
const fixture=JSON.parse(fs.readFileSync(process.argv[2],'utf8'));
if(!fixture.origin.startsWith('http://127.0.0.1:')) throw Error('Loopback fixture only');
const browser=await chromium.launch({headless:true,args:['--no-sandbox']});
const output=path.dirname(process.argv[2]);
try {
 for(const width of [1440,390]) {
  const context=await browser.newContext({viewport:{width,height:900}});const page=await context.newPage();
  const errors=[];page.on('pageerror',e=>errors.push(e.message));
  await page.goto(fixture.origin+'/login');
  const consent=page.locator('#terms-consent');await expect(consent).toBeChecked();
  await page.getByRole('button',{name:'站点服务条款',exact:true}).click();
  await expect(page.getByText('补丁站点 · 站点服务条款')).toBeVisible();
  await page.screenshot({path:path.join(output,`terms-${width}.png`)});
  await page.keyboard.press('Escape');
  await page.getByLabel('邮箱地址',{exact:true}).fill(fixture.admin_email);
  await page.getByLabel('密码',{exact:true}).fill(fixture.admin_password);
  await consent.uncheck();await page.getByRole('button',{name:/登 录/}).click();await expect(page.getByText('请阅读并同意站点服务条款')).toBeVisible();
  await consent.check();await page.getByRole('button',{name:/登 录/}).click();await page.waitForURL('**/app');await page.goto(fixture.origin+'/admin');
  await expect(page.getByText('今日收入',{exact:true})).toBeVisible();await expect(page.getByText('第三方实收',{exact:true})).toHaveCount(0);
  await page.goto(fixture.origin+'/admin/users');
  await page.getByRole('combobox',{name:'按套餐筛选用户'}).selectOption(String(fixture.plan));
  await expect(page.getByText('patch@example.test',{exact:true})).toBeVisible();
  await page.screenshot({path:path.join(output,`users-${width}.png`)});
  await page.goto(fixture.origin+'/admin/nodes');
  const row=page.getByRole('row').filter({hasText:'原始节点'});await row.getByRole('button',{name:'复制',exact:true}).click();
  const dialog=page.getByRole('dialog');await expect(dialog.getByRole('button',{name:'关闭',exact:true})).toBeVisible();await expect(dialog.getByLabel('节点名称',{exact:true})).toHaveValue('原始节点 副本');
  await expect(dialog.getByLabel('连接端口',{exact:true})).toHaveValue('20443');
  await page.screenshot({path:path.join(output,`copy-${width}.png`)});await page.keyboard.press('Escape');
  await page.goto(fixture.origin+'/admin/audit');await page.getByRole('combobox',{name:'筛选操作类型'}).selectOption('ticket.auto_close');await page.getByRole('button',{name:'筛选',exact:true}).click();
  await expect(page.getByText('工单自动关闭',{exact:true}).last()).toBeVisible();await page.screenshot({path:path.join(output,`audit-${width}.png`)});
  await page.goto(fixture.origin+'/admin/servers');await expect(page.getByText('累计代理流量',{exact:true})).toBeVisible();
  const overflow=await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth+1);if(overflow)throw Error('Document overflow at '+width);
  if(width===1440) {
   const me=await (await page.request.get(fixture.origin+'/api/me')).json();
   const settings=await (await page.request.get(fixture.origin+'/api/admin/settings')).json();
   const headers={'Origin':fixture.origin,'X-Requested-With':'Astriva','X-CSRF-Token':me.csrf};
   const update=await page.request.put(fixture.origin+'/api/admin/settings',{headers,data:{...settings,tos_url:'https://terms.example.test/terms'}});expect(update.status()).toBe(200);
   const anon=await browser.newContext({viewport:{width:390,height:844}});const terms=await anon.newPage();
   await terms.route('https://terms.example.test/**',route=>route.fulfill({contentType:'text/html; charset=utf-8',body:'<p>自定义条款测试</p><script>document.body.textContent="SCRIPT EXECUTED"</script>'}));
   await terms.goto(fixture.origin+'/login');await terms.getByRole('button',{name:'站点服务条款',exact:true}).click();
   await terms.screenshot({path:path.join(output,'custom-terms.png')});
   await expect(terms.frameLocator('iframe').getByText('自定义条款测试')).toBeVisible();await expect(terms.frameLocator('iframe').getByText('SCRIPT EXECUTED')).toHaveCount(0);
   await anon.close();const next=await update.json();expect((await page.request.put(fixture.origin+'/api/admin/settings',{headers,data:{...next,tos_url:''}})).status()).toBe(200);
  }
  if(errors.length)throw Error(errors.join('\n'));await context.close();
 }
 console.log('PASS desktop/mobile terms consent, live filters, prefilled node copy, income placement and traffic display');
} finally {await browser.close();}
