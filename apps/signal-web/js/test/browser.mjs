// Run browser.html in a headless Chromium and wait for its verdict, over
// the DevTools protocol (no Playwright package needed: node's WebSocket).
//
//   node js/test/browser.mjs <chrome binary> <page url> [timeout s]
//
// Prints the page's result (JSON) and exits 0 on 'pass'.

import { spawn } from 'child_process';
import fs from 'fs';
import os from 'os';
import path from 'path';

const [chrome, url, timeoutS = '120'] = process.argv.slice(2);
const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'signal-web-chrome-'));
const browser = spawn(chrome, [
  '--no-sandbox', '--headless', '--remote-debugging-port=0', `--user-data-dir=${profile}`,
  '--autoplay-policy=no-user-gesture-required', 'about:blank',
], { stdio: ['ignore', 'ignore', 'pipe'] });

const done = (code, text) => {
  if (text) console.log(text);
  // The profile folder goes once the browser has let go of it.
  browser.once('exit', () => {
    try { fs.rmSync(profile, { recursive: true, force: true }); } catch {}
    process.exit(code);
  });
  browser.kill();
};
setTimeout(() => done(2, `timed out after ${timeoutS} s`), Number(timeoutS) * 1000);

// The browser says its DevTools address on stderr.
const wsUrl = await new Promise((resolve) => {
  let seen = '';
  browser.stderr.on('data', (d) => {
    seen += d;
    const m = seen.match(/DevTools listening on (ws:\/\/\S+)/);
    if (m) resolve(m[1]);
  });
});
const port = new URL(wsUrl).port;
const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
const page = targets.find((t) => t.type === 'page');
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((r) => (ws.onopen = r));
let id = 0;
const waiting = new Map();
ws.onmessage = (e) => {
  const m = JSON.parse(e.data);
  if (m.id && waiting.has(m.id)) { waiting.get(m.id)(m.result); waiting.delete(m.id); }
};
const send = (method, params = {}) => new Promise((r) => { const n = ++id; waiting.set(n, r); ws.send(JSON.stringify({ id: n, method, params })); });

await send('Page.enable');
await send('Page.navigate', { url });
for (;;) {
  await new Promise((r) => setTimeout(r, 500));
  const { result } = await send('Runtime.evaluate', { expression: 'JSON.stringify([document.title, document.getElementById("out")?.textContent])', returnByValue: true });
  const [title, out] = JSON.parse(result?.value ?? '["", ""]');
  if (title && !title.endsWith('pending')) done(title.endsWith('pass') ? 0 : 1, `${title}\n${out}`);
}
