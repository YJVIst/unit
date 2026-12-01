import fs from 'node:fs';
import { createRequire } from 'node:module';
const require = createRequire(new URL('../web/package.json', import.meta.url));
const { chromium, expect } = require('@playwright/test');
const f = JSON.parse(fs.readFileSync(process.argv[2]));
if (!f.origin.startsWith('http://127.0.0.1:')) throw Error('Isolated fixture only');
const browser = await chromium.launch({ args: ['--no-sandbox'] });
const errors = [];
try {
 for (const role of ['admin', 'user']) {
  const context = await browser.newContext({ baseURL: f.origin });
  const res = await context.request.post('/api/login', {
   data: { email: role === 'admin' ? f.email : f.user_email, password: role === 'admin' ? f.password : f.user_password },
   headers: { Origin: f.origin, 'X-Requested-With': 'Astriva' }
  });
  expect(res.status()).toBe(200);
  const p = await context.newPage();p.on('pageerror', e => errors.push(e.message));
  for (const width of [1440, 1024, 768, 390, 320]) {
   await p.setViewportSize({ width, height: 1000 });
   const routes = role === 'admin' ? ['/admin/settings', '/admin/security'] : ['/app/security'];
   for (const path of routes) {
    await p.goto(path);
    const isSettings = path.endsWith('/settings');
    const titles = isSettings ? ['基本信息', '站点图标与外观'] : ['登录会话', '修改邮箱', '个人资料', '修改密码'];
    for (const title of titles) await expect(p.getByRole('heading', {name:title, exact:true})).toBeVisible();
    const grid = p.locator('.security-grid');await expect(grid).toHaveCount(1);
    for (const title of titles) await expect(grid.getByRole('heading', {name:title, exact:true})).toHaveCount(1);
    expect(await p.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1)).toBe(true);
    const layout = await grid.evaluate(el => {
     const cards = [...el.querySelectorAll(':scope > .masonry-item > .card')];
     return { columns: getComputedStyle(el).display === 'flex' ? 1 : 2, cards: cards.map(c => {
      const r=c.getBoundingClientRect(); return {x:r.x,y:r.y,w:r.width,h:r.height,overflow:c.scrollWidth>c.clientWidth+1};
     }) };
    });
    expect(layout.cards.every(c => c.x >= -1 && c.x+c.w <= width+1 && !c.overflow)).toBe(true);
    if (isSettings && layout.columns === 2) {
     expect(Math.abs(layout.cards[0].y-layout.cards[1].y)).toBeLessThanOrEqual(1);
     expect(Math.abs(layout.cards[0].x-layout.cards[1].x)).toBeGreaterThan(100);
    }
    // Every card shares a column edge/width; no forced equal-height rows or overlaps.
    const edges = [...new Set(layout.cards.map(c => Math.round(c.x)))];
    expect(edges.length).toBe(Number(layout.columns));
    for (const edge of edges) {
     const cards=layout.cards.filter(c => Math.round(c.x)===edge).sort((a,b)=>a.y-b.y);
     for(let i=1;i<cards.length;i++) expect(cards[i].y-cards[i-1].y-cards[i-1].h).toBeGreaterThanOrEqual(18);
    }
    expect(Math.max(...layout.cards.map(c=>c.w))-Math.min(...layout.cards.map(c=>c.w))).toBeLessThanOrEqual(1);
    await p.screenshot({ path: `${f.output}/${role}-${isSettings?'settings':'security'}-${width}.png`, fullPage:true });
   }
  }
  if (role === 'admin') {
   await p.goto('/admin/settings');
   const basic=p.locator('.card').filter({has:p.getByRole('heading',{name:'基本信息',exact:true})});
   await basic.getByLabel('站点名称',{exact:true}).fill('布局验证站点');
   await basic.getByRole('button',{name:'保存设置',exact:true}).click();
   await expect(p.getByText('站点设置已保存',{exact:true})).toBeVisible();
   await p.reload();await expect(basic.getByLabel('站点名称',{exact:true})).toHaveValue('布局验证站点');
   const appearance=p.locator('.card').filter({has:p.getByRole('heading',{name:'站点图标与外观',exact:true})});
   await appearance.getByRole('button',{name:'保存外观',exact:true}).click();
   await expect(appearance.getByText('设置已保存',{exact:true})).toBeVisible();
   await expect.poll(() => p.locator('.masonry-grid').evaluate(el => {
    const boxes=[...el.querySelectorAll(':scope > .masonry-item > .card')].map(c=>c.getBoundingClientRect());
    return boxes.every((a,i)=>boxes.every((b,j)=>i===j||a.right<=b.left||b.right<=a.left||a.bottom<=b.top||b.bottom<=a.top));
   })).toBe(true);
  }
  await p.goto(role==='admin'?'/admin/security':'/app/security');
  const sessions=p.locator('.sessions-card');await sessions.getByRole('button',{name:'退出全部会话',exact:true}).click();
  await expect(p.getByRole('dialog')).toBeVisible();await p.getByRole('dialog').getByRole('button',{name:'取消',exact:true}).click();
  await expect(p.getByRole('dialog')).toHaveCount(0);
  const email=p.locator('.masonry-item > .card').filter({has:p.getByRole('heading',{name:'修改邮箱',exact:true})});
  await expect(email.locator('input[type=email]')).toBeVisible();
  await email.locator('input[type=email]').fill('new-mail@example.test');
  await p.setViewportSize({width:1440,height:1000});
  await expect(email.locator('input[type=email]')).toHaveValue('new-mail@example.test');
  await p.setViewportSize({width:390,height:1000});
  await expect(email.locator('input[type=email]')).toHaveValue('new-mail@example.test');
  await context.close();
 }
 expect(errors).toEqual([]);
 console.log('PASS settings/security masonry: admin/user, 1440/1024/768/390/320, aligned cards, no overflow; save/reload and session dialog intact');
} catch (error) {
 for (const [i,c] of browser.contexts().entries()) for (const [j,p] of c.pages().entries()) await p.screenshot({path:`${f.output}/layout-failure-${i}-${j}.png`,fullPage:true}).catch(()=>{});
 throw error;
} finally { await browser.close(); }
