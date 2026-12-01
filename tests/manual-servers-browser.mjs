import fs from 'node:fs';
import {createRequire} from 'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));
const {chromium,expect}=require('@playwright/test');
const f=JSON.parse(fs.readFileSync(process.argv[2]));
if(!f.origin.startsWith('http://127.0.0.1:'))throw Error('isolated fixture required');
const b=await chromium.launch({headless:true,args:['--no-sandbox']});
try {
 for(const width of [1440,390]) {
  const c=await b.newContext({viewport:{width,height:950}}),p=await c.newPage(),errors=[];p.on('pageerror',e=>errors.push(e.message));
  await p.goto(f.origin+'/login');await p.getByLabel('邮箱地址',{exact:true}).fill(f.email);await p.getByLabel('密码',{exact:true}).fill(f.password);await p.getByRole('button',{name:/登 录/}).click();await p.waitForURL('**/app');
  await p.goto(f.origin+'/admin/servers');await p.getByRole('button',{name:'添加服务器',exact:true}).click();
  const dialog=p.getByRole('dialog');await expect(dialog.locator('input')).toHaveCount(2);await p.getByLabel('服务器名称',{exact:true}).fill('Browser-'+width);await p.getByLabel('启用 BBR / FQ').check();await p.getByRole('button',{name:'生成接入命令',exact:true}).click();
  await expect(p.getByLabel('安装命令')).toHaveValue(/curl -fsSL/);await p.getByRole('button',{name:'完成',exact:true}).click();
  await p.getByLabel('搜索服务器').fill('Browser-'+width);await p.getByRole('button',{name:'编辑信息',exact:true}).click();await p.getByLabel('服务器名称',{exact:true}).fill('Renamed-'+width);await p.getByRole('button',{name:'保存',exact:true}).click();await p.getByLabel('搜索服务器').fill('Renamed-'+width);
  await expect(p.getByRole('heading',{name:'Renamed-'+width})).toBeVisible();await expect(p.getByText(/SSH/)).toHaveCount(0);await expect(p.getByRole('button',{name:'手动接入',exact:true})).toHaveCount(0);
  expect(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true);
  await p.getByRole('button',{name:'删除',exact:true}).click();await expect(p.getByLabel('强制删除，同时删除该服务器下的全部节点')).toBeVisible();const box=await dialog.boundingBox();expect(box.x).toBeGreaterThanOrEqual(0);expect(box.x+box.width).toBeLessThanOrEqual(width+1);
  await p.screenshot({path:f.output+'/manual-servers-'+width+'.png'});await p.getByRole('button',{name:'确认删除',exact:true}).click();await expect(p.getByRole('heading',{name:'Renamed-'+width})).toHaveCount(0);expect(errors).toEqual([]);await c.close();
 }
 console.log('PASS desktop/mobile manual enrollment, BBR, edit/delete dialogs, removed SSH controls, no layout overflow or page errors');
} finally {await b.close();}
