// Focused UI regression; local test controller, mocked delivery requests, no real mail.
import fs from 'node:fs';
import {createRequire} from 'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));
const {chromium,expect}=require('@playwright/test');
const f=JSON.parse(fs.readFileSync(process.argv[2]));
if(!f.origin.startsWith('http://127.0.0.1:'))throw Error('Isolated loopback site required');
const browser=await chromium.launch({headless:true,args:['--no-sandbox']});
try {
 for(const width of [1440,390]) for(const [path,endpoint,emailLogin] of [
  ['/register','/api/register/email-code',false],
  ['/login','/api/login/email/request',true],
  ['/forgot-password','/api/password-reset/request',false],
 ]) {
  const ctx=await browser.newContext({viewport:{width,height:950}}),page=await ctx.newPage(),errors=[];
  page.on('pageerror',e=>errors.push(e.message));
  const now=Date.UTC(2030,0,1);await page.clock.setFixedTime(new Date(now));
  let calls=0;
  await page.route('**'+endpoint,async route=>{
   calls++;
   expect(route.request().postDataJSON().email).toMatch(/@(?:mail\.)?example\.test$/);
   await route.fulfill({status:calls===1?400:200,json:calls===1?{error:'测试发送失败'}:{ok:true,message:'验证码请求已提交'}});
  });
  await page.goto(f.origin+path);
  if(emailLogin)await page.getByRole('button',{name:'邮箱验证码登录',exact:true}).click();
  await page.getByLabel('邮箱地址',{exact:true}).fill(path==='/register'?'cooldown'+width:'cooldown'+width+'@example.test');
  const send=page.getByRole('button',{name:'发送验证码',exact:true});
  await send.click();await expect(page.getByText('测试发送失败',{exact:true})).toBeVisible();await expect(send).toBeEnabled();expect(calls).toBe(1);
  await send.click();const countdown=page.getByRole('button',{name:'60 秒后重发',exact:true});await expect(countdown).toBeDisabled();expect(calls).toBe(2);
  await countdown.evaluate(button=>button.click());expect(calls).toBe(2);
  if(path==='/register'){
   await page.getByLabel('邮箱地址',{exact:true}).fill('changed'+width);await page.getByLabel('邮箱后缀').selectOption('mail.example.test');await expect(countdown).toBeDisabled();
  }
  await page.clock.setFixedTime(new Date(now+59000));await expect(page.getByRole('button',{name:'1 秒后重发',exact:true})).toBeDisabled();expect(calls).toBe(2);
  await page.clock.setFixedTime(new Date(now+60000));await expect(send).toBeEnabled();await send.click();await expect(page.getByRole('button',{name:'60 秒后重发',exact:true})).toBeDisabled();expect(calls).toBe(3);
  expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1)).toBe(true);expect(errors).toEqual([]);
  if(path==='/register')await page.screenshot({path:f.output+'/registration-cooldown-'+width+'.png'});
  await ctx.close();console.log('PASS',width,path,'failure retry, 60-second lock, blocked repeats, expiry and resend');
 }
}finally{await browser.close();}
