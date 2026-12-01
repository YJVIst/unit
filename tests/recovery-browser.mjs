// Real backend + local TLS SMTP capture. No production accounts or mail recipients.
import fs from 'node:fs';
import {createRequire} from 'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));
const {chromium,expect}=require('@playwright/test');
const origin=process.env.ASTRIVA_BROWSER_ORIGIN||'http://127.0.0.1:18221';
const email=process.env.ASTRIVA_RECOVERY_EMAIL,file=process.env.ASTRIVA_RECOVERY_CODE_FILE;
if(!email?.endsWith('.test')||!file)throw Error('Isolated test account and SMTP capture file required');
const b=await chromium.launch({args:['--no-sandbox']});const errors=[];
try{
 const c=await b.newContext({viewport:{width:390,height:844}});const p=await c.newPage();p.on('pageerror',e=>errors.push(e.message));
 await p.goto(origin+'/login');await p.getByRole('button',{name:'忘记密码？',exact:true}).click();await expect(p).toHaveURL(/\/forgot-password$/);
 await p.getByLabel('邮箱地址').fill(email);
 if(fs.existsSync(file))fs.unlinkSync(file);
 await p.getByRole('button',{name:'发送验证码',exact:true}).click();
 await expect(p.getByText(/如果该邮箱对应可用账户/)).toBeVisible();
 await expect(p.getByRole('button',{name:/秒后重发/})).toBeDisabled();
 await expect.poll(()=>fs.existsSync(file)?JSON.parse(fs.readFileSync(file)).email:'',{timeout:30000}).toBe(email);
 const code=JSON.parse(fs.readFileSync(file)).code;
 await p.getByLabel('邮箱验证码').fill(code);await p.getByLabel('新密码',{exact:true}).fill('Browser-recovered-password-2026');await p.getByLabel('确认密码',{exact:true}).fill('Mismatch-password-2026');
 await p.getByRole('button',{name:'重置密码',exact:true}).click();await expect(p.getByText('两次输入的密码不一致',{exact:true})).toBeVisible();
 await p.getByLabel('确认密码',{exact:true}).fill('Browser-recovered-password-2026');await p.getByRole('button',{name:'重置密码',exact:true}).click();
 await expect(p).toHaveURL(/\/login$/);await expect(p.getByText(/密码已重置，原登录会话已失效/)).toBeVisible();
 await p.getByLabel('邮箱地址').fill(email);await p.getByLabel('密码',{exact:true}).fill('Browser-recovered-password-2026');await p.getByRole('button',{name:'登 录',exact:true}).click();await expect(p).toHaveURL(/\/app/);
 expect(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true);expect(errors).toEqual([]);
 console.log('PASS browser login recovery entry, actual TLS email, resend cooldown, confirmation, reset/login and mobile overflow');
}finally{await b.close()}
