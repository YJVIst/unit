import fs from 'node:fs';
import path from 'node:path';
import {spawn} from 'node:child_process';
import {createRequire} from 'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));const {chromium,webkit,expect}=require('@playwright/test');
const env={...process.env};for(const line of fs.readFileSync(env.ASTRIVA_TEST_ENV,'utf8').split('\n')){if(line&&!line.startsWith('#')){const i=line.indexOf('=');env[line.slice(0,i)]=line.slice(i+1);}}
if(!new URL(env.DATABASE_URL).pathname.endsWith('_test'))throw Error('Requires isolated test database');
const fixture=JSON.parse(fs.readFileSync(process.argv[3],'utf8')),catalog=JSON.parse(fs.readFileSync(new URL('../protocol/node-options.json',import.meta.url),'utf8'));
const output=path.join(fixture.root,'protocol-browser');fs.mkdirSync(output,{recursive:true,mode:0o700});
const log=fs.openSync(path.join(output,'server.log'),'w',0o600),server=spawn(process.argv[2],['serve'],{env,stdio:['ignore',log,log]}),origin=env.ASTRIVA_ORIGIN,errors=[];
try {
 for(let i=0;i<100;i++){try{if((await fetch(origin+'/api/health')).ok)break;}catch{}await new Promise(r=>setTimeout(r,100));}
 for(const [engine,width] of [[chromium,1440],[chromium,390],[webkit,320]]){
  const browser=await engine.launch({headless:true,...(engine===webkit&&process.env.ASTRIVA_TEST_WEBKIT_EXECUTABLE?{executablePath:process.env.ASTRIVA_TEST_WEBKIT_EXECUTABLE}:{})});try {
   const page=await browser.newPage({viewport:{width,height:950}});page.on('pageerror',e=>errors.push(e.message));
   await page.goto(origin+'/login');await page.getByLabel('邮箱地址').fill(fixture.admin_email);await page.getByLabel('密码',{exact:true}).fill(fixture.admin_password);await page.getByRole('button',{name:'登 录',exact:true}).click();await expect(page).toHaveURL(origin+'/app');
   await page.getByRole('button',{name:'管理后台',exact:true}).click();
   if(width<600){const toggle=page.getByRole('button',{name:'打开导航'});if(await toggle.count())await toggle.click();}
   await page.getByRole('button',{name:'节点管理',exact:true}).click();
   let i=0;
   for(const protocol of catalog.protocols){
    await page.getByRole('button',{name:'添加节点',exact:true}).click();await expect(page.getByRole('heading',{name:'选择节点协议'})).toBeVisible();
    await page.getByRole('button',{name:protocol.label,exact:true}).click();const dialog=page.getByRole('dialog');
    await dialog.getByLabel('节点名称',{exact:true}).fill('UI '+width+' '+protocol.id);await dialog.getByLabel('所属服务器').selectOption(String(fixture.server_id));await dialog.getByLabel('连接地址',{exact:true}).fill('node.example.test');await dialog.getByLabel('连接端口',{exact:true}).fill(String(30000+width+i++));
    const cert=dialog.getByLabel('证书域名',{exact:true});if(await cert.count())await cert.fill('node.example.test');
    await dialog.getByLabel('Protocols',{exact:false}).check();
    await dialog.getByText('高级选项',{exact:true}).click();
    expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true);
    expect(await dialog.evaluate(e=>e.scrollWidth<=e.clientWidth+1)).toBe(true);
    if(['vless','naive','shadowtls'].includes(protocol.id))await page.screenshot({path:path.join(output,engine.name()+'-'+width+'-'+protocol.id+'.png'),fullPage:true});
    const saved=page.waitForResponse(r=>r.url().endsWith('/api/admin/nodes')&&r.request().method()==='POST');
    await dialog.getByRole('button',{name:'保存',exact:true}).click();const response=await saved;expect(response.status(),await response.text()).toBe(200);await expect(dialog).toHaveCount(0);
   }
  }finally{await browser.close();}
 }
 if(errors.length)throw Error(errors.join('\n'));console.log('PASS 12 protocol forms saved on desktop Chromium, mobile Chromium and mobile WebKit; no overflow or browser exceptions');
}finally{server.kill('SIGTERM');await new Promise(r=>server.once('exit',r));fs.closeSync(log);}
