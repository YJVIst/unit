import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));
const {chromium,expect}=require('@playwright/test');
const f=JSON.parse(fs.readFileSync(process.argv[2],'utf8'));
if(!f.origin.startsWith('http://127.0.0.1:'))throw Error('Isolated loopback fixture only');
const browser=await chromium.launch({headless:true,args:['--no-sandbox']});
const results=[];
try {
 for(const width of [1440,1024,768,390,320]) {
  const context=await browser.newContext({viewport:{width,height:960},reducedMotion:'reduce'}),page=await context.newPage();
  const errors=[];page.on('pageerror',e=>errors.push(e.message));
  await page.goto(f.origin+'/');
  await expect(page.getByRole('heading',{level:1})).toContainText('让连接发生');
  await expect(page).toHaveTitle('Astriva · 首页');
  await expect(page.locator('.landing-brand').first()).toContainText('Astriva');
  await expect(page.getByRole('button',{name:/暂停动效|播放动效/})).toHaveCount(0);
  await expect(page.getByRole('link',{name:'帮助与支持'})).toHaveCount(0);
  expect(await page.locator('.landing-satellite').evaluate(e=>getComputedStyle(e).animationName)).toBe('none');
  if(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth+1))throw Error('Overflow '+width);
  // Interactive and textual elements must fit, even if decorative artwork extends outward.
  const clipped=await page.locator('.landing h1,.landing h2,.landing h3,.landing a,.landing button,.landing summary').evaluateAll(es=>es.filter(e=>{const r=e.getBoundingClientRect();return r.width>0&&r.height>0&&r.top>=0&&(r.left< -1||r.right>innerWidth+1)}).map(e=>e.textContent));
  expect(clipped).toEqual([]);
  if(width<761) {
   await page.getByRole('button',{name:'展开导航'}).click();
   await expect(page.getByRole('navigation',{name:'首页导航'})).toBeVisible();
   await page.getByRole('navigation').getByRole('link',{name:'常见问题'}).click();
   await expect(page.getByRole('button',{name:'展开导航'})).toHaveAttribute('aria-expanded','false');
  }
  const plans=page.getByRole('region',{name:'套餐与价格'});
  await expect(plans.getByRole('article')).toHaveCount(2);
  const standard=plans.getByRole('article').filter({hasText:'标准套餐'});
  await expect(standard.locator('.landing-plan-description')).toHaveText('首行说明\n第二行说明');
  expect(await standard.locator('.landing-plan-description').evaluate(e=>getComputedStyle(e).whiteSpace)).toBe('pre-wrap');
  for(const [label,amount] of [['月付','¥12.99'],['年付','¥99.00'],['一次性','¥0.00'],['重置流量（每次）','¥2.50']]){
   await expect(standard.getByText(label,{exact:true}).locator('..')).toContainText(amount);
  }
  await expect(standard.getByText('季付',{exact:true})).toHaveCount(0);
  const rows=standard.locator('.landing-plan-pricing dl').first().locator(':scope > div');
  const bounds=await rows.evaluateAll(es=>es.map(e=>e.getBoundingClientRect().toJSON()));
  expect(bounds.every((r,i)=>i===0||r.top>=bounds[i-1].bottom-1)).toBe(true);
  await expect(plans.getByText('暂未开放新购')).toBeVisible();
  if(width<761)await page.getByRole('button',{name:'展开导航'}).click();
  await page.getByRole('navigation').getByRole('link',{name:'套餐与价格'}).click();
  await expect(page).toHaveURL(/#plans$/);
  expect(await plans.evaluate(e=>e.scrollWidth<=e.clientWidth+1)).toBe(true);
  const question=page.locator('summary').first();await question.click();
  await expect(page.locator('details').first()).toHaveAttribute('open','');
  await question.click();await page.evaluate(()=>scrollTo(0,0));
  await page.screenshot({path:path.join(f.output,`landing-${width}.png`),fullPage:true});
  await page.locator('.landing-hero-actions').getByRole('link',{name:'开启你的连接'}).click();
  await expect(page).toHaveURL(/\/register$/);
  await expect(page.getByLabel('确认密码',{exact:true})).toBeVisible();
  expect(errors).toEqual([]);results.push({width,overflow:false,scriptErrors:0});await context.close();
 }
 console.log('PASS homepage at 1440/1024/768/390/320px; mobile navigation, FAQ, registration entry and reduced motion');
 const guest=await browser.newContext({reducedMotion:'reduce'}),pricing=await guest.newPage();
 await pricing.route('**/api/public/plans',route=>route.fulfill({status:503,json:{error:'unavailable'}}),{times:1});
 await pricing.goto(f.origin+'/#plans');
 await pricing.getByRole('button',{name:'重试'}).click();
 await expect(pricing.locator('#plans article')).toHaveCount(2);
 await expect(pricing.getByRole('heading',{name:'套餐与价格'})).toBeInViewport();
 await pricing.goto(f.origin+'/');
 await pricing.route('**/api/public/plans',route=>route.fulfill({json:{items:[]}}));
 await pricing.reload({waitUntil:'networkidle'});
 await expect(pricing.locator('#plans, .landing-nav a[href="#plans"]')).toHaveCount(0);
 await guest.close();
 console.log('PASS guest pricing deep link, retry, and empty catalog');
 const context=await browser.newContext({viewport:{width:1440,height:960}}),p=await context.newPage();
 await p.goto(f.origin+'/');await expect(p.getByRole('heading',{level:1})).toContainText('让连接发生');
 expect(await p.locator('.landing-satellite').evaluate(e=>getComputedStyle(e).animationPlayState)).toBe('running');
 await p.locator('.landing-nav-login').click();
 await p.getByLabel('邮箱地址',{exact:true}).fill(f.email);await p.getByLabel('密码',{exact:true}).fill(f.password);
 await p.getByRole('button',{name:/登 录/}).click();await p.waitForURL('**/app');
 await p.goto(f.origin+'/');await expect(p.getByRole('heading',{level:1})).toContainText('让连接发生');
 await expect(p.locator('.landing-hero-actions a').first()).toHaveText('进入用户中心');
 await p.locator('.landing-nav-login').click();await expect(p).toHaveURL(/\/app$/);
 await p.goto(f.origin+'/admin');await expect(p.getByText('当前邮件队列',{exact:true})).toBeVisible();
 const auth=await (await context.request.get(f.origin+'/api/me')).json();
 const settings=await (await context.request.get(f.origin+'/api/admin/settings')).json();
 const save=await context.request.put(f.origin+'/api/admin/settings',{headers:{Origin:f.origin,'X-Requested-With':'Astriva','X-CSRF-Token':auth.csrf},data:{...settings,site_name:'星际实验室',registration_open:false,tos_enabled:true,tos_url:''}});
 expect(save.status()).toBe(200);
 const anon=await browser.newContext({viewport:{width:390,height:844}}),a=await anon.newPage();
 await a.goto(f.origin+'/');await expect(a.locator('.landing-brand').first()).toContainText('星际实验室');
 await expect(a.locator('.landing-hero-actions a').first()).toHaveText('登录账户');
 expect(await a.locator('a[href="/register"]').count()).toBe(0);
 await expect(a.getByRole('link',{name:'服务条款',exact:true})).toBeVisible();
 await a.getByRole('link',{name:'服务条款',exact:true}).click();await expect(a).toHaveURL(/\/terms$/);
 await expect(a.getByRole('heading',{name:'星际实验室 · 站点服务条款'})).toBeVisible();
 await p.goto(f.origin+'/');await p.getByRole('link',{name:'服务条款',exact:true}).click();await expect(p).toHaveURL(/\/terms$/);
 await expect(p.getByRole('heading',{name:'星际实验室 · 站点服务条款'})).toBeVisible();
 const longName='星际连接与数字生活服务中心的自定义站点名称';
 await a.route('**/api/public',async route=>{
  const response=await route.fetch();const data=await response.json();
  await route.fulfill({response,json:{...data,site_name:longName,appearance:{...data.appearance,icon:'/logo.svg?landing-fixture'}}});
 });
 await a.setViewportSize({width:320,height:844});await a.goto(f.origin+'/');
 await expect(a.locator('.landing-header .landing-brand span')).toHaveText(longName);
 await expect(a.locator('.landing-header .landing-brand img')).toHaveAttribute('src','/logo.svg?landing-fixture');
 expect(await a.locator('.landing-header .landing-brand').evaluate(e=>{const r=e.getBoundingClientRect();return r.height<=72 && r.right<=innerWidth})).toBe(true);
 expect(await a.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true);
 console.log('PASS default animation, real sign-in, authenticated homepage and existing dashboards; dynamic brand, closed registration and terms');
 fs.writeFileSync(path.join(f.output,'landing-result.json'),JSON.stringify(results,null,2));
 await anon.close();await context.close();
} finally {await browser.close();}
