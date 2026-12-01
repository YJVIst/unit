import fs from 'node:fs';import{createRequire}from'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));const{chromium,expect}=require('@playwright/test');const f=JSON.parse(fs.readFileSync(process.argv[2]));
if(!f.origin.startsWith('http://127.0.0.1:'))throw Error('Isolated fixture only');
const browser=await chromium.launch({args:['--no-sandbox']});
try{
 const c=await browser.newContext({baseURL:f.origin});const login=await c.request.post('/api/login',{data:{email:f.email,password:f.password},headers:{Origin:f.origin,'X-Requested-With':'Astriva'}});expect(login.status()).toBe(200);
 const p=await c.newPage(),errors=[];p.on('pageerror',e=>errors.push(e.message));
 await p.goto('/admin/settings');await expect(p.getByRole('tab',{name:'站点信息',exact:true})).toBeVisible();await expect(p.getByRole('tab',{name:'订阅管理',exact:true})).toHaveCount(0);
 await expect(p.getByRole('button',{name:'订阅防火墙',exact:true})).toHaveCount(1);
 await p.goto('/admin/subscription-logs');await expect(p.getByRole('heading',{name:'订阅日志',exact:true})).toBeVisible();
 await p.getByLabel('用户名 / 邮箱',{exact:true}).fill(f.user_email);await p.getByLabel('客户端 UA',{exact:true}).fill('concurrent');await p.getByRole('button',{name:'筛选',exact:true}).click();
 await expect(p.getByRole('cell',{name:'concurrent',exact:true})).toHaveCount(1);await expect(p.getByRole('cell',{name:'40',exact:true})).toHaveCount(1);
 await p.getByRole('button',{name:'清空筛选',exact:true}).click();await p.getByLabel('每页数量',{exact:true}).selectOption('20');await expect(p.getByRole('button',{name:'下一页',exact:true})).toBeEnabled();await p.getByRole('button',{name:'下一页',exact:true}).click();await expect(p.getByRole('button',{name:'上一页',exact:true})).toBeEnabled();
 await p.goto('/admin/subscription-alerts');await p.getByRole('button',{name:'添加规则',exact:true}).click();let d=p.getByRole('dialog');await d.getByLabel('规则名称',{exact:true}).fill('浏览器规则');await d.getByLabel('异常类型',{exact:true}).selectOption('requests');await d.getByLabel('触发阈值（超过时告警）',{exact:true}).fill('999999');await d.getByRole('button',{name:'保存规则',exact:true}).click();await expect(d).toHaveCount(0);
 let row=p.getByRole('row').filter({has:p.getByRole('cell',{name:'浏览器规则',exact:true})});await expect(row).toBeVisible();await row.getByRole('button',{name:'编辑',exact:true}).click();await d.getByLabel('规则名称',{exact:true}).fill('浏览器规则已编辑');await d.getByRole('button',{name:'保存规则',exact:true}).click();row=p.getByRole('row').filter({has:p.getByRole('cell',{name:'浏览器规则已编辑',exact:true})});await row.getByRole('button',{name:'删除',exact:true}).click();await d.getByRole('button',{name:'取消',exact:true}).click();await expect(row).toBeVisible();await row.getByRole('button',{name:'删除',exact:true}).click();await d.getByRole('button',{name:'确认删除',exact:true}).click();await expect(row).toHaveCount(0);
 await p.getByLabel('告警状态',{exact:true}).selectOption('');await p.getByRole('button',{name:'筛选',exact:true}).click();await p.getByRole('button',{name:'证据详情',exact:true}).first().click();await expect(d).toBeVisible();await d.getByLabel('证据类型',{exact:true}).selectOption('query');await expect(d.locator('tbody tr').first()).toBeVisible();await expect(d.getByText('GET',{exact:false}).first()).toBeVisible();await d.getByRole('button',{name:'关闭详情',exact:true}).click();
 const open=p.getByRole('row').filter({has:p.getByRole('button',{name:'处理',exact:true})}).first();await open.getByRole('button',{name:'处理',exact:true}).click();await d.getByLabel('处理方式',{exact:true}).selectOption('resolve');await d.getByRole('button',{name:'确认处理',exact:true}).click();await expect(d).toHaveCount(0);
 await p.goto('/admin/subscription-firewall');await expect(p.getByRole('heading',{name:'订阅防火墙',exact:true})).toBeVisible();await p.getByRole('button',{name:'保存订阅规则',exact:true}).click();await expect(p.getByRole('status')).toContainText('已保存');
 for(const width of[1440,390,320]){
  await p.setViewportSize({width,height:1000});
  for(const route of['subscription-logs','subscription-alerts','subscription-firewall']){
   await p.goto('/admin/'+route);await expect(p.getByRole('heading',{name:{'subscription-logs':'订阅日志','subscription-alerts':'订阅告警','subscription-firewall':'订阅防火墙'}[route],exact:true})).toBeVisible();
   expect(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true);
   await p.screenshot({path:`${f.output}/${route}-${width}.png`,fullPage:true});
  }
  await p.goto('/admin/subscription-alerts');await p.getByRole('button',{name:'添加规则',exact:true}).click();expect(await d.evaluate(el=>{const r=el.getBoundingClientRect();return r.left>=0&&r.right<=innerWidth+1&&el.scrollWidth<=el.clientWidth+1})).toBe(true);await d.getByRole('button',{name:'取消',exact:true}).click();
 }
 expect(errors).toEqual([]);await c.close();console.log('PASS subscription UI: independent navigation, filters/pagination, rule CRUD/cancel, evidence, handle, firewall save, desktop/mobile, no overflow or JS errors');
}catch(error){for(const[ci,c]of browser.contexts().entries())for(const[pi,p]of c.pages().entries()){await p.screenshot({path:`${f.output}/subscription-failure-${ci}-${pi}.png`,fullPage:true}).catch(()=>{});console.log('UI notices',await p.locator('.notice,.message').allTextContents());}throw error;}finally{await browser.close()}
