// Render the six HTML files captured by tickets_mail.py, without sending mail.
import fs from 'node:fs';
import path from 'node:path';
import {createRequire} from 'node:module';
const require=createRequire(new URL('../web/package.json',import.meta.url));
const {chromium,expect}=require('@playwright/test');
const source=path.resolve(process.argv[2]),output=path.resolve(process.argv[3]);
fs.mkdirSync(output,{recursive:true,mode:0o700});
const browser=await chromium.launch({headless:true,args:['--no-sandbox']});
try {
 const page=await browser.newPage();
 for(const kind of ['verification','notice','expiry','traffic','login','ticket_reply']) {
  await page.setContent(fs.readFileSync(path.join(source,kind+'-preview.html'),'utf8'));
  for(const width of [320,390,680]) {
   await page.setViewportSize({width,height:1000});
   await expect.poll(()=>page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true);
   await expect(page.locator('h1')).toBeVisible();
   await page.screenshot({path:path.join(output,`${kind}-${width}.png`),fullPage:true});
  }
 }
 console.log('PASS all six HTML emails at 320/390/680px with no horizontal overflow');
} finally {await browser.close();}
