// Run the web engine's browser tests in a headless Chromium, over the
// DevTools protocol (no test framework: Node's own WebSocket).
//   node web/engine/test/run.mjs [test…] [--shot page.html out.png [--size WxH] [--drag x0,y0,x1,y1]]
//   (`views/…`: the session's views page, web-canvas's example; the shot
//   waits for its canvases to paint and reports what they drew)
// Chromium: $CHROME, else Playwright's headless shell under ~/.cache.
// Prints one JSON line per test and exits non-zero if any failed.
import { spawn } from 'node:child_process';
import { mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { join } from 'node:path';
import { leader, serve } from './serve.mjs';

function chrome() {
  if (process.env.CHROME) return process.env.CHROME;
  const cache = join(homedir(), '.cache/ms-playwright');
  const shell = readdirSync(cache).filter((name) => name.startsWith('chromium_headless_shell-')).sort().pop();
  if (!shell) throw new Error('no Chromium: set CHROME');
  return join(cache, shell, 'chrome-headless-shell-linux64/chrome-headless-shell');
}

async function launch() {
  const profile = mkdtempSync(join(tmpdir(), 'web-engine-chrome-'));
  const child = spawn(chrome(), [
    '--headless', '--remote-debugging-port=0', `--user-data-dir=${profile}`,
    '--autoplay-policy=no-user-gesture-required', '--no-first-run', '--no-sandbox',
    '--enable-unsafe-swiftshader', '--use-angle=swiftshader',
  ], { stdio: ['ignore', 'ignore', 'pipe'] });
  const url = await new Promise((done, fail) => {
    const timer = setTimeout(() => fail(new Error('Chromium did not start in 20 s')), 20000);
    let seen = '';
    child.stderr.on('data', (data) => {
      seen += data;
      const match = /DevTools listening on (ws:\/\/\S+)/.exec(seen);
      if (match) {
        clearTimeout(timer);
        done(match[1]);
      }
    });
    child.on('exit', (code) => fail(new Error(`Chromium exited ${code}: ${seen.slice(-500)}`)));
  });
  const socket = new WebSocket(url);
  await new Promise((done) => socket.addEventListener('open', done, { once: true }));
  let id = 0;
  const waiting = new Map();
  const events = [];
  socket.addEventListener('message', (event) => {
    const message = JSON.parse(event.data);
    if (message.id && waiting.has(message.id)) {
      const { done, fail } = waiting.get(message.id);
      waiting.delete(message.id);
      message.error ? fail(new Error(JSON.stringify(message.error))) : done(message.result);
    } else if (message.method) events.push(message);
  });
  const send = (method, params = {}, sessionId) =>
    new Promise((done, fail) => {
      waiting.set(++id, { done, fail });
      socket.send(JSON.stringify({ id, method, params, sessionId }));
    });
  return {
    send,
    events,
    close() {
      socket.close();
      child.kill('SIGTERM');
      setTimeout(() => rmSync(profile, { recursive: true, force: true }), 500);
    },
  };
}

async function page(browser, url, { width = 1280, height = 800 } = {}) {
  const { targetId } = await browser.send('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await browser.send('Target.attachToTarget', { targetId, flatten: true });
  const send = (method, params) => browser.send(method, params, sessionId);
  await send('Runtime.enable');
  await send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
  await send('Page.enable');
  await send('Page.navigate', { url });
  const evaluate = async (expression, timeout = 60000) => {
    const result = await send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true, timeout });
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? JSON.stringify(result.exceptionDetails));
    return result.result.value;
  };
  for (let tries = 0; tries < 200 && !(await evaluate('document.readyState === "complete"')); tries++) await new Promise((done) => setTimeout(done, 50));
  return { send, evaluate };
}

const args = process.argv.slice(2);
const shotAt = args.indexOf('--shot');
const shot = shotAt >= 0 ? args.splice(shotAt, 3).slice(1) : null;
const dragAt = args.indexOf('--drag');
const drag = dragAt >= 0 ? args.splice(dragAt, 2)[1].split(',').map(Number) : null;
const sizeAt = args.indexOf('--size');
const [width, height] = sizeAt >= 0 ? args.splice(sizeAt, 2)[1].split('x').map(Number) : [1280, 800];

/** The views page painted: every widget canvas sized and drawn on, twice over a second apart. */
const viewsPainted = `new Promise((done) => {
  const drawn = () => [...document.querySelectorAll('canvas')].map((canvas) => {
    if (!canvas.width || !canvas.height) return { size: [0, 0], inked: 0 };
    const pixels = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height).data;
    let inked = 0;
    for (let k = 3; k < pixels.length; k += 4 * 7) if (pixels[k] > 0) inked++;
    return { size: [canvas.width, canvas.height], inked: inked / (pixels.length / (4 * 7)) };
  });
  const began = performance.now();
  const check = () => {
    const canvases = drawn();
    if ((canvases.length && canvases[0].inked > 0.05) || performance.now() - began > 30000) {
      return setTimeout(() => { const c = drawn(); window.facts = { ok: c.length > 0 && c[0].inked > 0.05, canvases: c }; done(); }, 1000);
    }
    setTimeout(check, 100);
  };
  check();
})`;
const server = await serve();
leader(server);
const base = `http://127.0.0.1:${server.address().port}/`;
const browser = await launch();
let failed = false;
try {
  if (shot) {
    const [path, out] = shot;
    const tab = await page(browser, base + path, { width, height });
    await tab.evaluate(path.startsWith('views/') ? viewsPainted : 'window.ready ?? Promise.resolve()', 45000);
    if (drag) {
      // A mouse drag, as a person makes one: down, moves, up.
      const [x0, y0, x1, y1] = drag;
      const mouse = (type, x, y, buttons) => tab.send('Input.dispatchMouseEvent', { type, x, y, button: 'left', buttons, clickCount: 1 });
      await mouse('mouseMoved', x0, y0, 0);
      await mouse('mousePressed', x0, y0, 1);
      for (let k = 1; k <= 10; k++) await mouse('mouseMoved', x0 + ((x1 - x0) * k) / 10, y0 + ((y1 - y0) * k) / 10, 1);
      await mouse('mouseReleased', x1, y1, 0);
      await new Promise((done) => setTimeout(done, 1000));
    }
    const { data } = await tab.send('Page.captureScreenshot', { format: 'png' });
    writeFileSync(out, Buffer.from(data, 'base64'));
    const facts = await tab.evaluate('window.facts ?? null');
    console.log(JSON.stringify({ shot: out, facts }));
    if (facts && facts.ok === false) failed = true;
  } else {
    const tab = await page(browser, base + 'test/index.html');
    await tab.evaluate('new Promise((done) => { const check = () => window.tests ? done() : setTimeout(check, 20); check(); })');
    const names = args.length ? args : await tab.evaluate('Object.keys(window.tests)');
    for (const name of names) {
      let result;
      try {
        result = await tab.evaluate(`window.tests[${JSON.stringify(name)}]()`, 120000);
      } catch (why) {
        result = { ok: false, why: String(why) };
      }
      console.log(JSON.stringify({ test: name, ...result }));
      if (!result?.ok) failed = true;
    }
  }
} finally {
  const logs = browser.events.filter((e) => e.method === 'Runtime.exceptionThrown' || (e.method === 'Runtime.consoleAPICalled' && ['error', 'warning'].includes(e.params.type)));
  for (const e of logs) {
    const said = e.params.args?.map((a) => a.value ?? a.description).join(' ') ?? e.params.exceptionDetails?.exception?.description;
    console.error('page:', String(said ?? JSON.stringify(e.params)).slice(0, 1500));
  }
  browser.close();
  server.close();
}
process.exit(failed ? 1 : 0);
