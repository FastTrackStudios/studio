// The public demo (docs/apps.md, "The public demo"): `/demo` on Session, Ignition
// and Signal, each in a browser of its own (a fresh profile each: nothing shared
// but the sandbox on Drive), no sign-in.
//
//   node tests/web/demo-check.mjs <shots dir>            # LIVE='https://{app}.fasttrackstudio.app'
//   DX=target/dx NODE_URL=http://127.0.0.1:8096 DEMO_SPACE=demo node tests/web/demo-check.mjs <shots dir>
//
// The second form serves each app's bundle locally with `/studio/api` proxied to a
// Drive node (HTTP and the /sync WebSocket) that holds a sandbox, as the deploy does.
//
// Checks: each /demo opens the set with no sign-in and no console error, at a phone's
// and a desktop's width (screenshots); the banner's countdown matches the node's own
// `resets_at`; /demo is noindex (live); a press of play in one app is followed by the
// others; and (RESET=1, waits for the reset) after the reset every page is back to the
// original (not playing) with the epoch changed.
import { spawn } from "node:child_process";
import { createServer, request as httpRequest } from "node:http";
import { connect } from "node:net";
import { readFile, mkdir, writeFile, readdir, mkdtemp, rm } from "node:fs/promises";
import { existsSync } from "node:fs";
import { join, extname, normalize } from "node:path";
import { homedir, tmpdir } from "node:os";

const shots = process.argv[2] ?? join(tmpdir(), "demo-shots");
const live = process.env.LIVE;
const dx = process.env.DX ?? "target/dx";
const nodeUrl = process.env.NODE_URL && new URL(process.env.NODE_URL);
const space = process.env.DEMO_SPACE ?? "demo";
const APPS = [
  { name: "session", package: "session-web" },
  { name: "ignition", package: "ignition-web" },
  { name: "signal", package: "signal-web-app" },
];

async function chromePath() {
  if (process.env.CHROME) return process.env.CHROME;
  const cache = join(homedir(), ".cache/ms-playwright");
  for (const dir of (await readdir(cache)).sort().reverse()) {
    const path = join(cache, dir, "chrome-headless-shell-linux64/chrome-headless-shell");
    if (existsSync(path)) return path;
  }
  throw new Error("no headless Chrome: set CHROME");
}

const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm", ".css": "text/css", ".json": "application/json", ".svg": "image/svg+xml", ".png": "image/png", ".woff2": "font/woff2" };
const filesOnly = ["/assets/", "/stage/", "/engine/", "/signal/", "/_site/"];

// An app's bundle at the root of an origin of its own, `/studio/api` to the node.
function serve(root) {
  const server = createServer(async (req, res) => {
    const url = new URL(req.url, "http://x");
    if (url.pathname.startsWith("/studio/api")) {
      const upstream = httpRequest({ host: nodeUrl.hostname, port: nodeUrl.port, path: req.url.slice("/studio/api".length) || "/", method: req.method, headers: { ...req.headers, host: nodeUrl.host } }, (answer) => {
        res.writeHead(answer.statusCode, answer.headers);
        answer.pipe(res);
      });
      upstream.on("error", () => res.writeHead(502).end());
      req.pipe(upstream);
      return;
    }
    const headers = { "cross-origin-opener-policy": "same-origin", "cross-origin-embedder-policy": "require-corp" };
    if (url.pathname === "/config.json") return res.writeHead(200, { ...headers, "content-type": "application/json" }).end(JSON.stringify({ drive: "/studio/api", callback: "/auth/callback", demo: space }));
    const path = normalize(decodeURIComponent(url.pathname)).replace(/^(\.\.[/\\])+/, "");
    let file = join(root, path);
    if (!existsSync(file) || path.endsWith("/")) {
      if (path.startsWith("/stage/") && path.endsWith("/")) file = join(root, "stage/index.html");
      else if (filesOnly.some((folder) => path.startsWith(folder))) return res.writeHead(404, headers).end();
      else file = join(root, "index.html");
    }
    try {
      res.writeHead(200, { ...headers, "content-type": types[extname(file)] ?? "application/octet-stream" }).end(await readFile(file));
    } catch {
      res.writeHead(404, headers).end();
    }
  });
  server.on("upgrade", (req, socket, head) => {
    const upstream = connect(Number(nodeUrl.port), nodeUrl.hostname, () => {
      upstream.write(`${req.method} ${req.url.slice("/studio/api".length) || "/"} HTTP/1.1\r\n` + Object.entries({ ...req.headers, host: nodeUrl.host }).map(([k, v]) => `${k}: ${v}`).join("\r\n") + "\r\n\r\n");
      upstream.write(head);
      socket.pipe(upstream).pipe(socket);
    });
    upstream.on("error", () => socket.destroy());
    socket.on("error", () => upstream.destroy());
  });
  return new Promise((ok) => server.listen(0, "127.0.0.1", () => ok(server)));
}

// One browser: its own process and profile, like a visitor's incognito window.
async function browser(label) {
  const profile = await mkdtemp(join(tmpdir(), `demo-chrome-${label}-`));
  const chrome = spawn(await chromePath(), [
    "--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--enable-unsafe-webgpu", "--use-angle=swiftshader",
    "--enable-features=Vulkan", "--use-vulkan=swiftshader", "--enable-unsafe-swiftshader", "--hide-scrollbars", "--autoplay-policy=no-user-gesture-required",
  ], { stdio: ["ignore", "ignore", "pipe"] });
  const url = await new Promise((ok, fail) => {
    let text = "";
    const timer = setTimeout(() => fail(new Error("Chrome didn't start")), 20000);
    chrome.stderr.on("data", (chunk) => {
      text += chunk;
      const found = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (found) { clearTimeout(timer); ok(found[1]); }
    });
  });
  const socket = new WebSocket(url);
  await new Promise((ok) => socket.addEventListener("open", ok, { once: true }));
  let next = 1;
  const waiting = new Map();
  const errors = [];
  socket.addEventListener("message", ({ data }) => {
    const message = JSON.parse(data);
    if (message.id && waiting.has(message.id)) {
      const { ok, fail } = waiting.get(message.id);
      waiting.delete(message.id);
      message.error ? fail(new Error(message.error.message)) : ok(message.result);
    } else if (message.method === "Runtime.exceptionThrown") {
      errors.push("exception: " + (message.params.exceptionDetails.exception?.description ?? message.params.exceptionDetails.text));
    } else if (message.method === "Runtime.consoleAPICalled") {
      const said = message.params.args.map((a) => a.value ?? a.description).join(" ").slice(0, 400);
      if (message.params.type === "error" || /panick/.test(said)) errors.push("console.error: " + said);
    } else if (message.method === "Log.entryAdded" && message.params.entry.level === "error") {
      errors.push(`log (${message.params.entry.source}): ${message.params.entry.text} ${message.params.entry.url ?? ""}`.slice(0, 400));
    }
  });
  const send = (method, params = {}, sessionId) => new Promise((ok, fail) => {
    const id = next++;
    waiting.set(id, { ok, fail });
    socket.send(JSON.stringify({ id, method, params, sessionId }));
  });
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  const page = (method, params) => send(method, params, sessionId);
  await page("Page.enable");
  await page("Runtime.enable");
  await page("Log.enable");
  const js = async (expression) => {
    const { result, exceptionDetails } = await page("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  };
  const until = async (expression, ms = 30000) => {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      try { const value = await js(expression); if (value) return value; } catch {}
      await new Promise((ok) => setTimeout(ok, 150));
    }
    return null;
  };
  const view = (width, height, mobile) => page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile });
  const shot = async (name) => {
    const { data } = await page("Page.captureScreenshot", { format: "png" });
    await writeFile(join(shots, name + ".png"), Buffer.from(data, "base64"));
  };
  const press = (selector) => js(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  const close = async () => {
    try { await send("Browser.close"); } catch {}
    socket.close();
    await new Promise((ok) => { if (chrome.exitCode !== null) ok(); else chrome.once("exit", ok); setTimeout(ok, 3000); });
    if (chrome.exitCode === null) chrome.kill("SIGKILL");
    await rm(profile, { recursive: true, force: true });
  };
  return { page, js, until, view, shot, press, errors, close };
}

const results = [];
function check(name, passed, detail = "") {
  results.push({ name, passed, detail });
  console.log(`${passed ? "ok  " : "FAIL"} ${name}${detail ? " — " + detail : ""}`);
}
const wait = (ms) => new Promise((ok) => setTimeout(ok, ms));

async function run() {
  await mkdir(shots, { recursive: true });
  const origins = {};
  const servers = [];
  for (const app of APPS) {
    if (live) { origins[app.name] = live.replace("{app}", app.name).replace(/\/$/, ""); continue; }
    const root = join(dx, app.package, "release/web/public");
    if (!existsSync(join(root, "index.html"))) { check(`${app.name}: bundled`, false, `no ${root}/index.html`); continue; }
    const server = await serve(root);
    servers.push(server);
    origins[app.name] = `http://127.0.0.1:${server.address().port}`;
  }
  const apps = APPS.filter((app) => origins[app.name]);
  const clients = {};
  for (const app of apps) clients[app.name] = await browser(app.name);
  const status = async (app) => (await fetch(origins[app.name] + "/studio/api/sandbox/status", { cache: "no-store" })).json();

  try {
    // 1. Each app's /demo, in its own browser: the set opens, no sign-in, no errors; phone and desktop.
    for (const app of apps) {
      const c = clients[app.name];
      const origin = origins[app.name];
      const head = await fetch(origin + "/demo", { redirect: "manual" });
      check(`${app.name}: /demo answers the app (200, html)`, head.status === 200 && /text\/html/.test(head.headers.get("content-type") ?? ""), `${head.status}`);
      if (live) check(`${app.name}: /demo is noindex`, /noindex/i.test(head.headers.get("x-robots-tag") ?? ""), head.headers.get("x-robots-tag") ?? "no X-Robots-Tag");
      await c.view(1440, 900, false);
      await c.page("Page.navigate", { url: origin + "/demo" });
      const banner = await c.until(`document.querySelector("[data-demo-banner] [data-demo-text]")?.innerText`, 60000);
      check(`${app.name}: the demo banner shows`, !!banner && /^Demo — live, shared with everyone here/.test(banner), banner ?? "no banner");
      check(`${app.name}: no sign-in asked`, !(await c.js(`!!document.querySelector("[data-sign-in]")`)));
      const opened = await c.until(`!document.querySelector("[data-opening]") && !!document.querySelector("[data-home-pill]")`, 60000);
      check(`${app.name}: the set opens`, !!opened);
      await wait(1500);
      await c.shot(`${app.name}-demo-desktop`);
      await c.view(390, 844, true);
      await wait(800);
      await c.shot(`${app.name}-demo-phone`);
      await c.view(1440, 900, false);
      check(`${app.name}: no console errors`, c.errors.length === 0, c.errors.slice(0, 3).join(" | "));
    }

    // 2. The countdown matches the node's timer.
    for (const app of apps) {
      const c = clients[app.name];
      const before = await status(app);
      const text = await c.js(`document.querySelector("[data-demo-text]")?.innerText`);
      const shown = text?.match(/resets in (\d+):(\d\d)/);
      const after = await status(app);
      const left = (after.resets_at - after.now) / 1000;
      const said = shown ? Number(shown[1]) * 60 + Number(shown[2]) : NaN;
      check(`${app.name}: the countdown matches the node's reset time`, Math.abs(said - left) <= 3, `banner ${shown?.[0] ?? text}, node ${left.toFixed(1)} s (epoch ${before.epoch})`);
    }

    // 3. One presses play, the others follow (Session → Ignition, Signal).
    const [first, ...others] = apps;
    const lead = clients[first.name];
    await lead.until(`!!document.querySelector("[data-home-press=play-the-set]")`, 20000);
    const startedAt = (await status(first)).epoch;
    const pressed = await lead.press("[data-home-press=play-the-set]");
    check(`${first.name}: pressed play`, !!pressed);
    for (const app of others) {
      const c = clients[app.name];
      const playing = await c.until(`document.querySelector("[data-home-press=now-toggle]")?.getAttribute("aria-label") === "Pause"`, 15000);
      check(`${app.name}: follows ${first.name}'s play, live`, !!playing);
      await c.shot(`${app.name}-demo-following`);
    }
    const toggled = await lead.press("[data-home-press=now-toggle]");
    check(`${first.name}: pressed pause`, !!toggled);
    for (const app of others) {
      const stopped = await clients[app.name].until(`document.querySelector("[data-home-press=now-toggle]")?.getAttribute("aria-label") === "Play"`, 15000);
      check(`${app.name}: follows ${first.name}'s pause`, !!stopped);
    }

    // 4. After the reset every page is back to the original.
    if (process.env.RESET) {
      await lead.press("[data-home-press=now-toggle]"); // playing again, to be thrown away
      for (const app of others) await clients[app.name].until(`document.querySelector("[data-home-press=now-toggle]")?.getAttribute("aria-label") === "Pause"`, 15000);
      const s = await status(first);
      const wait_ms = Math.max(0, s.resets_at - s.now) + 15000;
      console.log(`     waiting ${(wait_ms / 1000).toFixed(0)} s for the reset…`);
      await wait(wait_ms);
      const after = await status(first);
      check("the node reset (epoch changed)", after.epoch > startedAt, `epoch ${startedAt} → ${after.epoch}`);
      for (const app of apps) {
        const c = clients[app.name];
        const back = await c.until(`!document.querySelector("[data-opening]") && !!document.querySelector("[data-demo-text]") && document.querySelector("[data-home-press=now-toggle]")?.getAttribute("aria-label") !== "Pause"`, 60000);
        check(`${app.name}: back to the original after the reset (reloaded, not playing)`, !!back);
        await c.shot(`${app.name}-demo-after-reset`);
        check(`${app.name}: no console errors through the reset`, c.errors.length === 0, c.errors.slice(0, 3).join(" | "));
      }
    }
  } finally {
    for (const app of apps) await clients[app.name]?.close();
    for (const server of servers) server.close();
  }
  const failed = results.filter((r) => !r.passed);
  console.log(`\n${results.length - failed.length}/${results.length} checks passed`);
  process.exit(failed.length ? 1 : 0);
}

run().catch((why) => { console.error(why); process.exit(1); });
