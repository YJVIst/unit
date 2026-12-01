// Read-only authentication page checks. Provider fixture tests never bypass backend validation.
import fs from 'node:fs';
import {createRequire} from 'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));
const {chromium,webkit,expect}=require('@playwright/test');
const origin=process.env.ASTRIVA_BROWSER_ORIGIN||'http://127.0.0.1:18221';
const output=process.env.ASTRIVA_MOBILE_OUTPUT||'/tmp/astriva-mobile';
fs.mkdirSync(output,{recursive:true,mode:0o700});
const real=process.env.ASTRIVA_REAL_TURNSTILE==='1';
const report=[];
for(const [engine,type] of [['chromium',chromium],['webkit',webkit]]){
 const browser=await type.launch({headless:true,args:engine==='chromium'?['--no-sandbox']:[]});
 try{
  const context=await browser.newContext({viewport:{width:320,height:740},isMobile:true,hasTouch:true,locale:'zh-CN'});
  const page=await context.newPage();const errors=[];const consoleErrors=[];page.on('console',m=>{if(m.type()==='error')consoleErrors.push(m.text());});page.on('pageerror',e=>errors.push(e.message));
  await page.route('**/api/public',async route=>{const r=await route.fetch(),j=await r.json();j.registration_open=true;j.security={...j.security,email_whitelist:['example.test','mail.example.test'],turnstile_login:true,turnstile_register:true,turnstile_recovery:true,password_recovery:true,turnstile_site_key:real?'1x00000000000000000000AA':'fixture-site-key'};await route.fulfill({response:r,json:j});});
  if(!real)await page.route('https://challenges.cloudflare.com/turnstile/v0/api.js?render=explicit',route=>route.fulfill({contentType:'application/javascript',body:`window.__renders=[];window.turnstile={render:(el,o)=>{window.__renders.push(o.size);window.__options=o;const frame=document.createElement('iframe');frame.style.width=o.size==='compact'?'150px':'100%';frame.style.border='0';frame.style.display='block';frame.height=o.size==='compact'?'140':'65';frame.title='Cloudflare verification';el.append(frame);window.__frame=frame;setTimeout(()=>o.callback('fixture-token'),100);return 'fixture';},remove:()=>{window.__frame?.remove();}};`}));
  for(const path of ['/login','/register','/forgot-password']){
   await page.goto(origin+path);
   await expect(page.locator('.turnstile-widget')).toBeVisible();
   if(real) await expect(page.getByRole('button',{name:path==='/login'?'登 录':path==='/register'?'创建账户':'重置密码',exact:true})).toBeEnabled({timeout:60000});
   else await expect(page.locator('.turnstile-widget iframe').first()).toBeVisible();
   for(const width of [1440,1024,844,768,414,390,375,360,320,280,320]){
    await page.setViewportSize({width,height:740});
    await page.evaluate(()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))));
    if(real) await page.waitForTimeout(250);
    await expect.poll(()=>page.evaluate(()=>{const box=document.querySelector('.turnstile-widget').getBoundingClientRect();const host=document.querySelector('.turnstile-widget');const child=host.querySelector('iframe')||host.firstElementChild;const f=child?.getBoundingClientRect();return (!f||(f.left>=box.left-1&&f.right<=box.right+1))&&host.scrollWidth<=host.clientWidth&&document.documentElement.scrollWidth<=innerWidth;})).toBe(true);
    if(real) await expect(page.getByRole('button',{name:path==='/login'?'登 录':path==='/register'?'创建账户':'重置密码',exact:true})).toBeEnabled({timeout:60000});
    const compact=await page.locator('.turnstile-widget').evaluate(e=>e.classList.contains('is-compact'));
    const frames=page.frames().slice(1);
    expect(frames.length).toBeGreaterThan(0);
    const provider=frames.find(f=>real?f.url().includes('challenges.cloudflare.com'):true);
    const frameBox=await(await provider.frameElement()).boundingBox();
    const widgetBox=await page.locator('.turnstile-widget').boundingBox();
    expect(Math.abs(frameBox.height-(compact?140:65))).toBeLessThan(1);
    expect(Math.abs(frameBox.width-(compact?150:widgetBox.width))).toBeLessThan(2);
    expect(frameBox.x).toBeGreaterThanOrEqual(-1);
    expect(frameBox.x+frameBox.width).toBeLessThanOrEqual(width+1);
    if(width>=320)expect(compact).toBe(false);
    if(!real){
     await expect.poll(()=>page.evaluate(()=>window.__options.size===(document.querySelector('.turnstile-box').getBoundingClientRect().width<300?'compact':'flexible'))).toBe(true);
     const n=await page.evaluate(()=>window.__renders.length);
     await page.setViewportSize({width,height:480}); // software keyboard: width does not change
     await page.waitForTimeout(100);expect(await page.evaluate(()=>window.__renders.length)).toBe(n);
    }
   }
   if(!real){
    await page.evaluate(()=>window.__options['expired-callback']());
    if(path==='/register') {
     await expect(page.getByRole('button',{name:'创建账户',exact:true})).toBeEnabled();
     await page.getByRole('button',{name:'创建账户',exact:true}).click();
     await expect(page.getByText('请填写昵称',{exact:true})).toBeVisible();
    } else await expect(page.getByRole('button',{name:path==='/login'?'登 录':'重置密码',exact:true})).toBeDisabled();
    await page.getByRole('button',{name:'重新验证',exact:true}).click();
    await expect(page.getByRole('button',{name:path==='/login'?'登 录':path==='/register'?'创建账户':'重置密码',exact:true})).toBeEnabled();
    await page.evaluate(()=>window.__options['unsupported-callback']());
    await expect(page.getByText(/当前浏览器不支持安全验证/)).toBeVisible();
   }
   if(real) { await page.waitForTimeout(300); fs.writeFileSync(`${output}/${engine}-${path.slice(1)}-dom.json`, JSON.stringify(await page.evaluate(()=>({html:document.querySelector('.turnstile-box').outerHTML,buttonDisabled:document.querySelector('form button.primary').disabled})),null,2)); }
   if(real) { const frames=[]; for(const f of page.frames().slice(1)){frames.push({host:new URL(f.url()).host,box:await(await f.frameElement()).boundingBox()});} fs.writeFileSync(`${output}/${engine}-${path.slice(1)}-frames.json`,JSON.stringify({frames,consoleErrors},null,2)); }
   await page.screenshot({path:`${output}/${engine}-${path.slice(1)}${real?'-real':''}.png`,fullPage:true});
  }
  expect(errors).toEqual([]);report.push({engine,provider:real?'Cloudflare official test sitekey':'controlled fixture',widths:[280,320,360,375,390,414,768,844,1024,1440],login:true,register:true,recovery:true});
 }finally{await browser.close();}
}
fs.writeFileSync(output+`/report${real?'-real':''}.json`,JSON.stringify(report,null,2));
console.log('PASS desktop/mobile Turnstile layout, login/register/recovery, portrait/landscape; engines:',report.map(r=>r.engine).join(','),'; provider:',real?'real official test widget':'fixture incl keyboard, expiry, retry, unsupported browser');
