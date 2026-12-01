import fs from 'node:fs';import assert from 'node:assert/strict';import ts from '../web/node_modules/typescript/lib/typescript.js';
const code=ts.transpileModule(fs.readFileSync(new URL('../web/src/time.ts',import.meta.url),'utf8'),{compilerOptions:{module:ts.ModuleKind.ESNext,target:ts.ScriptTarget.ES2022}}).outputText;
const time=await import('data:text/javascript;base64,'+Buffer.from(code).toString('base64'));
for(const zone of ['UTC','America/Los_Angeles','Asia/Tokyo']){process.env.TZ=zone;assert.equal(time.hongKongYear('2029-12-31T16:00:00Z'),'2030');assert.equal(time.localTime('2030-01-01T16:30:00Z'),'2030-01-02T00:30');assert.equal(time.fromLocalTime('2030-01-02T00:30'),'2030-01-01T16:30:00.000Z');assert.equal(time.fromLocalTime('2030-01-02T00:30:45'),'2030-01-01T16:30:45.000Z');assert.equal(time.formatTime('2030-01-01T16:30:00Z'),'2030/01/02 00:30:00');}
console.log('PASS HKT display and datetime-local round trips at midnight, independent of browser/host timezone');
