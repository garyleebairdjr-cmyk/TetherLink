// THROWAWAY spike driver: node spikes/str0m/interop.mjs (uses desktop/node_modules/playwright).
import { spawn } from 'node:child_process';
import { createRequire } from 'node:module';
const require = createRequire(new URL('../../desktop/package.json', import.meta.url));
const { chromium } = require('playwright');
const bin = new URL('target/release/str0m-spike', import.meta.url).pathname;
const p = spawn(bin, [], { stdio: ['ignore', 'pipe', 'inherit'] });
let out = '';
const url = await new Promise(r => p.stdout.on('data', d => { out += d; const m = /URL (\S+)/.exec(out); if (m) r(m[1]); }));
const b = await chromium.launch({ args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream'] });
const page = await b.newPage();
await page.goto(url);
await page.waitForFunction(() => window.__result, null, { timeout: 30000 });
console.log('browser:', JSON.stringify(await page.evaluate(() => window.__result), null, 1));
await b.close();
await new Promise(r => p.on('exit', r));
console.log('str0m:\n' + out.trim());
