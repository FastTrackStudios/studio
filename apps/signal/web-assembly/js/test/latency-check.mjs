// The round trip on real hardware: demo.html?auto in a Chrome (or
// Chromium) on this machine's audio, the microphone allowed without a
// prompt, over the DevTools protocol. Prints the page's report (JSON).
//
//   node js/test/latency-check.mjs <chrome binary> <demo url, with ?auto…> [timeout s] [extra flags…]
//
// The url's words: `device=<part of its label>`, `channel=<1-based>`, `runs`,
// `play=<s>` (how long the rig runs after, for its glitch count).
// A loopback (cable, or the interface's) must take the output back to that
// input, or each run says null.

import { spawn } from 'child_process';
import fs from 'fs';
import os from 'os';
import path from 'path';

const [chrome, url, timeoutS = '60', ...extra] = process.argv.slice(2);
const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'signal-latency-chrome-'));
const browser = spawn(chrome, [
  '--headless=new', '--remote-debugging-port=0', `--user-data-dir=${profile}`,
  '--autoplay-policy=no-user-gesture-required', '--use-fake-ui-for-media-stream',
  '--no-first-run', '--no-default-browser-check', ...extra, 'about:blank',
], { stdio: ['ignore', 'ignore', 'pipe'] });

const done = (code, text) => {
  if (text) console.log(text);
  browser.once('exit', () => {
    try { fs.rmSync(profile, { recursive: true, force: true }); } catch {}
    process.exit(code);
  });
  browser.kill();
};
setTimeout(() => done(2, `timed out after ${timeoutS} s`), Number(timeoutS) * 1000);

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
  if (m.method === 'Runtime.consoleAPICalled') console.error('console:', m.params.args.map((a) => a.value ?? a.description).join(' '));
  if (m.method === 'Runtime.exceptionThrown') console.error('exception:', m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text);
};
const send = (method, params = {}) => new Promise((r) => { const n = ++id; waiting.set(n, r); ws.send(JSON.stringify({ id: n, method, params })); });

await send('Page.enable');
await send('Runtime.enable');
await send('Page.navigate', { url });
for (;;) {
  await new Promise((r) => setTimeout(r, 500));
  const { result } = await send('Runtime.evaluate', { expression: 'JSON.stringify([document.title, document.getElementById("stats")?.textContent])', returnByValue: true });
  const [title, out] = JSON.parse(result?.value ?? '["", ""]');
  if (title === 'latency done') done(0, out);
  if (title === 'latency failed') done(1, out);
}
