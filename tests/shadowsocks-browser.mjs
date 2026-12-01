import fs from 'node:fs';
import path from 'node:path';
import {spawn} from 'node:child_process';
import {createRequire} from 'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));const {chromium,webkit,expect}=require('@playwright/test');
const env={...process.env};for(const line of fs.readFileSync(env.ASTRIVA_TEST_ENV,'utf8').split('\n')){if(line&&!line.startsWith('#')){const i=line.indexOf('=');env[line.slice(0,i)]=line.slice(i+1);}}
if(!new URL(env.DATABASE_URL).pathname.endsWith('_test'))throw Error('Requires isolated test database');
const fixture=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));const output=path.join(fixture.root,'ss-browser');fs.mkdirSync(output,{recursive:true,mode:0o700});
const log=fs.openSync(path.join(output,'server.log'),'w',0o600);const server=spawn(process.argv[2],['serve'],{env,stdio:['ignore',log,log]});const origin=env.ASTRIVA_ORIGIN;const errors=[];
try{
 for(let i=0;i<100;i++){try{if((await fetch(origin+'/api/health')).ok)break;}catch{}await new Promise(r=>setTimeout(r,100));}
 for(const [engine,width] of [[chromium,1440],[chromium,390],[webkit,320]]){
  const browser=await engine.launch({headless:true});try{
   const page=await browser.newPage({viewport:{width,height:950}});page.on('pageerror',e=>errors.push(e.message));
   await page.goto(origin+'/login');await page.getByLabel('邮箱地址').fill(fixture.admin_email);await page.getByLabel('密码',{exact:true}).fill(fixture.admin_password);await page.getByRole('button',{name:'登 录',exact:true}).click();await expect(page).toHaveURL(origin+'/app');
   await page.getByRole('button',{name:'管理后台',exact:true}).click();
   if(width<600){const toggle=page.getByRole('button',{name:'打开导航'});if(await toggle.count())await toggle.click();}
   await page.getByRole('button',{name:'节点管理',exact:true}).click();await page.getByRole('button',{name:'添加节点',exact:true}).click();
   await expect(page.getByRole('heading',{name:'选择节点协议'})).toBeVisible();await expect(page.getByLabel('节点名称',{exact:true})).toHaveCount(0);
   await page.getByRole('button',{name:'Shadowsocks 2022 加密协议 · TCP'}).click();await expect(page.getByLabel('证书域名',{exact:true})).toHaveCount(0);await expect(page.getByRole('switch',{name:'允许不安全连接'})).toHaveCount(0);
   const cipher=page.getByLabel('加密类型');await expect(cipher.locator('option')).toHaveCount(3);await cipher.selectOption('2022-blake3-chacha20-poly1305');
   await expect(page.getByLabel('传输类型')).toHaveValue('tcp');await expect(page.getByLabel('传输类型')).toBeDisabled();await expect(page.getByLabel('Host',{exact:true})).toHaveCount(0);
   await page.getByLabel('伪装类型').selectOption('http');await page.getByLabel('Host',{exact:true}).fill('example.com');await page.getByLabel('节点名称',{exact:true}).fill('SS UI '+width);
   await page.getByLabel('所属服务器').selectOption(String(fixture.server_id));await page.getByLabel('连接地址',{exact:true}).fill('node.example.test');await page.getByLabel('连接端口',{exact:true}).fill(String(25000+width));await page.getByLabel('SS2022', {exact:false}).check();
   await expect.poll(()=>page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true);
   const dialog=page.getByRole('dialog');expect(await dialog.evaluate(e=>e.scrollWidth<=e.clientWidth+1)).toBe(true);
   await page.screenshot({path:path.join(output,engine.name()+'-'+width+'.png'),fullPage:true});
   await dialog.getByRole('button',{name:'保存',exact:true}).click();await expect(dialog).toHaveCount(0);
   const row=page.getByRole('row').filter({hasText:'SS UI '+width});await expect(row).toContainText('Shadowsocks');await expect(row).toContainText('2022-blake3-chacha20-poly1305');await row.getByRole('button',{name:'编辑',exact:true}).click();await expect(cipher).toHaveValue('2022-blake3-chacha20-poly1305');await expect(page.getByLabel('Host',{exact:true})).toHaveValue('example.com');
   await page.getByLabel('伪装类型').selectOption('none');await expect(page.getByLabel('Host',{exact:true})).toHaveCount(0);await page.getByRole('dialog').getByRole('button',{name:'保存',exact:true}).click();await expect(page.getByRole('dialog')).toHaveCount(0);
  }finally{await browser.close();}
 }
 if(errors.length)throw Error(errors.join('\n'));console.log('PASS protocol-first creation, three ciphers, TCP, conditional HTTP Host, editing, desktop/mobile Chromium and WebKit layout');
}finally{server.kill('SIGTERM');await new Promise(r=>server.once('exit',r));fs.closeSync(log);}
