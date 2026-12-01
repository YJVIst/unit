import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));
const {chromium,expect}=require('@playwright/test');
const f=JSON.parse(fs.readFileSync(process.argv[2]));
if(!f.origin.startsWith('http://127.0.0.1:'))throw Error('isolated fixture required');
const browser=await chromium.launch({headless:true,args:['--no-sandbox']});
try {
 for(const width of [1440,390,320]) {
  const c=await browser.newContext({viewport:{width,height:950}}),p=await c.newPage(),errors=[];
  p.on('pageerror',e=>errors.push(e.message));let retirementRequests=0;
  p.on('request',r=>{if(r.url().includes('/api/admin/server-retirements'))retirementRequests++});
  if(f.ui_dist) await p.route('**/*',async route=>{
   const req=route.request(),u=new URL(req.url());
   if(u.origin!==f.origin)return route.continue();
   if(req.resourceType()==='document')return route.fulfill({path:path.join(f.ui_dist,'index.html'),contentType:'text/html'});
   if(u.pathname.startsWith('/assets/'))return route.fulfill({path:path.join(f.ui_dist,path.basename(u.pathname)==='index.html'?'index.html':u.pathname),contentType:u.pathname.endsWith('.js')?'text/javascript':'text/css'});
   return route.continue();
  });
  let servers=[
   {id:1,name:'自动获取 IP',host:'192.0.2.1',inventory:{public_ip:'198.51.100.17',provider:'Hidden ISP',interfaces:[{name:'eth0',addresses:['10.0.0.3']}]},enable_bbr:true,network_tuning:{status:'applied'}},
   {id:2,name:'旧被控兼容',host:'203.0.113.42',enable_bbr:true,network_tuning:{status:'failed'}},
   {id:3,name:'IPv6 长地址服务器名称换行检查',host:'',inventory:{public_ip:'2001:db8:abcd:1234:5678:90ab:cdef:1234'},enable_bbr:true,network_tuning:{status:'partial'}},
   {id:4,name:'尚未接入',host:'',last_seen:null,running:false,agent_version:'',enable_bbr:false,network_tuning:{}},
  ].map(s=>({enabled:true,running:true,last_seen:new Date().toISOString(),agent_version:'0.10.3',core_version:'sing-box version 1.14.4-yjunit.5',desired_revision:'same',applied_revision:'same',traffic_upload:1024,traffic_download:2048,last_error:'',deploy_error:'',deploy_state:'',...s}));
  await p.route(/\/api\/admin\/servers(?:\/|\?|$)/,async route=>{
   const req=route.request(),u=new URL(req.url());
   if(req.method()==='GET' && u.pathname==='/api/admin/servers')return route.fulfill({json:{items:servers}});
   if(req.method()==='DELETE'){
    if(u.searchParams.get('force')!=='true')return route.fulfill({status:400,json:{error:'该服务器仍绑定节点'}});
    servers=servers.filter(s=>s.id!==Number(u.pathname.split('/').pop()));return route.fulfill({json:{cleanup:'pending'}});
   }
   return route.continue();
  });
  await p.clock.install();await p.goto(f.origin+'/login');
  await p.getByLabel('邮箱地址',{exact:true}).fill(f.email);await p.getByLabel('密码',{exact:true}).fill(f.password);await p.getByRole('button',{name:/登 录/}).click();await p.waitForURL('**/app');
  await p.goto(f.origin+'/admin/servers');
  const card=name=>p.locator('.server-card').filter({has:p.getByRole('heading',{name,exact:true})});
  await expect(card('自动获取 IP').locator('.server-card-head p')).toHaveText('198.51.100.17');
  await expect(card('旧被控兼容').locator('.server-card-head p')).toHaveText('203.0.113.42');
  await expect(card('尚未接入').locator('.server-card-head p')).toHaveText('等待接入');
  await expect(card('自动获取 IP').getByText('BBR',{exact:true})).toHaveClass(/green/);
  await expect(card('旧被控兼容').getByText('BBR',{exact:true})).toHaveClass(/red/);
  await expect(card('尚未接入').getByText('BBR',{exact:true})).toHaveCount(0);
  await expect(p.locator('.server-card details')).toHaveCount(0);
  for(const text of ['出口供应商','网卡地址','被控清理任务','Hidden ISP'])await expect(p.getByText(text,{exact:true})).toHaveCount(0);
  await p.getByLabel('搜索服务器').fill('198.51.100.17');await expect(p.locator('.server-card')).toHaveCount(1);
  await p.getByLabel('搜索服务器').fill('');await expect(p.locator('.server-card')).toHaveCount(4);
  servers[0].inventory.public_ip='198.51.100.18';await p.clock.runFor(5001);await expect(card('自动获取 IP').locator('.server-card-head p')).toHaveText('198.51.100.18');
  expect(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true);
  await p.screenshot({path:f.output+'/cards-'+width+'.png',fullPage:true});
  await card('自动获取 IP').getByRole('button',{name:'删除',exact:true}).click();
  const dialog=p.getByRole('dialog'),checkbox=p.getByLabel('强制删除，同时删除该服务器下的全部节点');
  const box=await checkbox.boundingBox(),textBox=await dialog.locator('.server-option > span').boundingBox();
  const lh=await dialog.locator('.server-option > span').evaluate(e=>parseFloat(getComputedStyle(e).lineHeight));
  expect(textBox.x).toBeGreaterThan(box.x+box.width);expect(Math.abs(box.y+box.height/2-textBox.y-lh/2)).toBeLessThan(4);
  await dialog.getByRole('button',{name:'确认删除'}).click();await expect(dialog.getByRole('alert')).toContainText('仍绑定节点');await p.clock.runFor(3200);await expect(dialog.getByRole('alert')).toBeVisible();
  await dialog.locator('.server-option > span').click();await expect(checkbox).toBeChecked();
  await p.screenshot({path:f.output+'/delete-'+width+'.png'});
  await dialog.getByRole('button',{name:'确认删除'}).click();await expect(dialog).toHaveCount(0);
  const message=p.getByRole('status').filter({hasText:'服务器已撤销接入'});await expect(message).toBeVisible();
  await p.clock.runFor(1500);await expect(message).toBeVisible();
  await card('旧被控兼容').getByRole('button',{name:'删除',exact:true}).click();await checkbox.check();await dialog.getByRole('button',{name:'确认删除'}).click();await expect(dialog).toHaveCount(0);
  await p.clock.runFor(1800);await expect(message).toBeVisible(); // new identical message has its own full lifetime
  await p.clock.runFor(1201);await expect(message).toHaveCount(0);
  await p.clock.runFor(5001);expect(retirementRequests).toBe(0);expect(errors).toEqual([]);
  await c.close();
 }
 console.log('PASS 1440/390/320 layouts; public/legacy/IPv6 IP; BBR states; aligned force checkbox; errors retained; success resets/expires at 3s; no retirement polling');
} finally {await browser.close();}
