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
  { name: "session", package: "session-app" },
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
// As the deploy's Caddy does: the prefix kept by the node (here stripped), the client's
// own address in X-Forwarded-For (a distinct one per origin, so each is its own visitor).
const prefixes = ["/studio/api", "/demo/api"];
const prefixOf = (path) => prefixes.find((prefix) => path === prefix || path.startsWith(prefix + "/") || path.startsWith(prefix + "?"));
let visitors = 0;
function serve(root) {
  const visitor = `198.51.100.${10 + visitors++}`;
  const server = createServer(async (req, res) => {
    const url = new URL(req.url, "http://x");
    const prefix = prefixOf(url.pathname);
    if (prefix) {
      const upstream = httpRequest({ host: nodeUrl.hostname, port: nodeUrl.port, path: req.url.slice(prefix.length) || "/", method: req.method, headers: { ...req.headers, host: nodeUrl.host, "x-forwarded-for": visitor } }, (answer) => {
        res.writeHead(answer.statusCode, answer.headers);
        answer.pipe(res);
      });
      upstream.on("error", () => res.writeHead(502).end());
      req.pipe(upstream);
      return;
    }
    const headers = { "cross-origin-opener-policy": "same-origin", "cross-origin-embedder-policy": "require-corp" };
    if (url.pathname === "/config.json") return res.writeHead(200, { ...headers, "content-type": "application/json" }).end(JSON.stringify({ drive: "/studio/api", callback: "/auth/callback", demo: { space, api: "/demo/api" } }));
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
      const prefix = prefixOf(new URL(req.url, "http://x").pathname) ?? "";
      upstream.write(`${req.method} ${req.url.slice(prefix.length) || "/"} HTTP/1.1\r\n` + Object.entries({ ...req.headers, host: nodeUrl.host, "x-forwarded-for": visitor }).map(([k, v]) => `${k}: ${v}`).join("\r\n") + "\r\n\r\n");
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
  const requests = []; // what the page asked for, in order (Network)
  const traces = []; // what the page says of itself ("demo: …" on the console)
  socket.addEventListener("message", ({ data }) => {
    const message = JSON.parse(data);
    if (message.method === "Runtime.consoleAPICalled" && message.params.type === "log") {
      const said = message.params.args.map((a) => a.value ?? a.description).join(" ");
      if (said.startsWith("demo: ")) traces.push(said);
    }
    if (message.method === "Network.requestWillBeSent") requests.push(`${message.params.request.method} ${message.params.request.url.replace(/^https?:\/\/[^/]+/, "")}`);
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
  await page("Network.enable");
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
  // A region of the page as the PNG it paints (the mixer is drawn on a canvas: its pixels are what changes).
  const clip = async (x, y, width, height) => (await page("Page.captureScreenshot", { format: "png", clip: { x, y, width, height, scale: 1 } })).data;
  const click = async (x, y) => {
    for (const type of ["mousePressed", "mouseReleased"]) await page("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
  };
  const navigate = (url) => page("Page.navigate", { url });
  const press = (selector) => js(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  const close = async () => {
    // A browser that is gone never answers: don't wait for it.
    try { await Promise.race([send("Browser.close"), new Promise((ok) => setTimeout(ok, 3000))]); } catch {}
    socket.close();
    await new Promise((ok) => { if (chrome.exitCode !== null) ok(); else chrome.once("exit", ok); setTimeout(ok, 3000); });
    if (chrome.exitCode === null) chrome.kill("SIGKILL");
    await rm(profile, { recursive: true, force: true });
  };
  return { page, js, until, view, shot, press, clip, click, navigate, errors, requests, traces, close };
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

  let editors = null;
  try {
    const only = process.env.ONLY ?? "";
    // 1. Each app's /demo, in its own browser: the set opens, no sign-in, no errors; phone and desktop.
    for (const app of ["edit", "lights"].includes(only) ? [] : apps) {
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
    for (const app of ["edit", "lights"].includes(only) ? [] : apps) {
      const c = clients[app.name];
      const before = await status(app);
      const text = await c.js(`document.querySelector("[data-demo-text]")?.innerText`);
      const shown = text?.match(/resets in (\d+):(\d\d)/);
      const after = await status(app);
      const left = (after.resets_at - after.now) / 1000;
      const said = shown ? Number(shown[1]) * 60 + Number(shown[2]) : NaN;
      check(`${app.name}: the countdown matches the node's reset time`, Math.abs(said - left) <= 3, `banner ${shown?.[0] ?? text}, node ${left.toFixed(1)} s (epoch ${before.epoch})`);
    }

    // 2b. The audio: a guest can have each song's reference proxy signed and read it by range
    //     (the Ogg's first bytes), and nothing the demo does not hold: not a made-up hash, not a
    //     file by location and path (a device's original, a multitrack).
    if (!["edit", "lights"].includes(only)) {
      const base = origins[apps[0].name] + "/demo/api";
      const guest = async (path, options) => fetch(base + path, { cache: "no-store", ...options });
      const songs = (await (await guest(`/tree?space=${space}&path=Studio/Songs`)).json()).entries.filter((e) => e.dir);
      let proxies = 0;
      let heard = 0;
      let big = 0;
      for (const song of songs) {
        const at = `Studio/Songs/${song.name}/Media/Proxies`;
        const listed = await guest(`/tree?space=${space}&path=${encodeURIComponent(at)}`);
        if (!listed.ok) continue;
        for (const file of (await listed.json()).entries.filter((e) => !e.dir)) {
          if (file.name !== "Reference.ogg") continue;
          proxies += 1;
          big = Math.max(big, file.size);
          const signed = await guest(`/media/sign?space=${space}`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ hash: file.hash }) });
          if (!signed.ok) continue;
          const read = await guest((await signed.json()).url, { headers: { range: "bytes=0-1023" } });
          const head = new Uint8Array(await read.arrayBuffer());
          if (read.status === 206 && head.length === 1024 && String.fromCharCode(...head.slice(0, 4)) === "OggS") heard += 1;
        }
      }
      check(`every song's reference proxy is signed and read by a guest`, proxies > 0 && heard === proxies, `${heard} of ${proxies} songs`);
      check(`no file in the demo's tree is a multitrack's size`, big > 0 && big < 64 * 1048576, `largest proxy ${(big / 1e6).toFixed(1)} MB`);
      const post = (body) => guest(`/media/sign?space=${space}`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
      check(`a guest cannot sign a hash the demo does not hold`, (await post({ hash: "0".repeat(64) })).status === 403);
      check(`a guest cannot sign a device's file by location and path`, (await post({ location: "THEBATTLESHIP", path: "Media/Reference.wav" })).status === 403);
    }

    // 3. One presses play, the others follow (Session → Ignition, Signal): each page's banner says where its transport is.
    const [first, ...others] = only === "edit" ? [apps[0]] : apps;
    const lead = clients[first.name];
    const transport = (c) => c.js(`(() => { const b = document.querySelector("[data-demo-banner]"); return b ? b.dataset.demoPlaying + ":" + b.dataset.demoSong : null })()`);
    if (!["edit", "lights"].includes(only)) await lead.until(`!!document.querySelector("[data-home-press=play-the-set]")`, 20000);
    const startedAt = (await status(first)).epoch;
    if (!["edit", "lights"].includes(only)) check(`${first.name}: starts stopped`, (await transport(lead)).startsWith("false"), await transport(lead));
    if (!["edit", "lights"].includes(only)) {
      const pressed = await lead.press("[data-home-press=play-the-set]");
      check(`${first.name}: pressed play`, !!pressed);
      const leading = await lead.until(`document.querySelector("[data-demo-banner]")?.dataset.demoPlaying === "true"`, 10000);
      check(`${first.name}: is playing`, !!leading, await transport(lead));
      const song = (await transport(lead)).split(":")[1];
      for (const app of others) {
        const c = clients[app.name];
        const playing = await c.until(`document.querySelector("[data-demo-banner]")?.dataset.demoPlaying === "true"`, 15000);
        check(`${app.name}: follows ${first.name}'s play, live`, !!playing, await transport(c));
        check(`${app.name}: on the same song as ${first.name}`, (await transport(c)).split(":")[1] === song, `${await transport(c)} vs ${song}`);
        await c.shot(`${app.name}-demo-following`);
      }
      await lead.press("[data-home-press=play-song]"); // pause, in the song's view
      const paused = await lead.until(`document.querySelector("[data-demo-banner]")?.dataset.demoPlaying === "false"`, 10000);
      check(`${first.name}: pressed pause`, !!paused, await transport(lead));
      for (const app of others) {
        const stopped = await clients[app.name].until(`document.querySelector("[data-demo-banner]")?.dataset.demoPlaying === "false"`, 15000);
        check(`${app.name}: follows ${first.name}'s pause`, !!stopped, await transport(clients[app.name]));
      }
      await lead.shot(`${first.name}-demo-after-pause`);
    }

    // 3a. Light shows (Ignition): the Overview names every song's show, and the stage plays the open
    //     song's show at the transport's seconds: lit by this page's engine (data-fed), its channels
    //     changing while the song plays, still while it is paused.
    const ignition = apps.find((app) => app.name === "ignition");
    if (ignition && (only === "" || only === "lights")) {
      const c = clients.ignition;
      await c.view(1440, 900, false);
      await c.navigate(origins.ignition + "/demo");
      await c.until(`!!document.querySelector("[data-home-pill]") && !document.querySelector("[data-opening]")`, 60000);
      await c.until(`document.querySelectorAll("[data-song-lights]").length > 0`, 20000);
      const kinds = await c.js(`[...document.querySelectorAll("[data-song-lights]")].map((e) => e.dataset.songLights)`);
      check(`ignition: the Overview names every song's light show`, kinds.length > 0 && kinds.every((kind) => kind === "show"), `${kinds.length} chips: ${[...new Set(kinds)].join(", ")}`);
      await c.shot("ignition-demo-overview-lights");
      const frame = `document.querySelector("iframe[data-stage-frame]")?.contentDocument?.querySelector("#ignition-stage-host")`;
      const attr = (name) => c.js(`${frame}?.getAttribute(${JSON.stringify(name)})`);
      for (let i = 0; i < 20 && !(await c.js(`!!document.querySelector("iframe[data-stage-frame]")`)); i++) {
        await c.press("[data-home-press=open-view]");
        await c.until(`!!document.querySelector("iframe[data-stage-frame]")`, 1500);
      }
      const built = await c.until(`(${frame}?.getAttribute("data-show") ?? "").startsWith("playing") || (${frame}?.getAttribute("data-show") ?? "").startsWith("failed")`, 240000);
      const said = await attr("data-show");
      check(`ignition: the stage builds the song's show`, !!built && (said ?? "").startsWith("playing"), said ?? `data-stage=${await attr("data-stage")}`);
      check(`ignition: the song's show lights the stage (this page's engine)`, (await attr("data-fed")) === "engine", `data-fed=${await attr("data-fed")}`);
      // The set opens on a song that is dark for its first 40 seconds (a film's intro): the next one lights at once.
      await c.until(`!!document.querySelector("[data-home-press=next]")`, 20000);
      await c.press("[data-home-press=next]");
      await c.until(`document.querySelector("[data-demo-banner]")?.dataset.demoSong === "1"`, 10000);
      await wait(8000);
      const rebuilt = await attr("data-show");
      check(`ignition: the next song's show is built too`, (rebuilt ?? "").startsWith("playing"), rebuilt ?? "");
      await c.until(`!!document.querySelector("[data-home-press=play-song]")`, 20000);
      const playing = await c.js(`document.querySelector("[data-demo-banner]")?.dataset.demoPlaying`);
      if (playing !== "true") await c.press("[data-home-press=play-song]");
      await c.until(`document.querySelector("[data-demo-banner]")?.dataset.demoPlaying === "true"`, 10000);
      const lit = new Set();
      const heard = [];
      const pictures = new Set();
      for (let i = 0; i < 24; i++) {
        lit.add(await attr("data-lit"));
        heard.push(await attr("data-song"));
        if (i % 6 === 5) pictures.add(await c.clip(250, 30, 1190, 650));
        await wait(500);
      }
      check(`ignition: the stage hears the song's seconds move`, new Set(heard).size >= 3, `data-song: ${heard.filter((_, i) => i % 4 === 0).join(" ")}`);
      check(`ignition: the lights change while the song plays`, lit.size >= 2 && pictures.size >= 2, `${lit.size} different counts of lit channels (${[...lit].join(" ")}), ${pictures.size} different pictures of the stage in 4`);
      await c.shot("ignition-demo-lights-playing");
      await c.press("[data-home-press=play-song]");
      await c.until(`document.querySelector("[data-demo-banner]")?.dataset.demoPlaying === "false"`, 10000);
      await wait(1500);
      const held = new Set();
      for (let i = 0; i < 6; i++) { held.add(await attr("data-lit")); await wait(400); }
      check(`ignition: the lights hold while the song is paused`, held.size === 1, `${[...held].join(" ")}`);
      await c.view(390, 844, true);
      await wait(1000);
      await c.shot("ignition-demo-lights-phone");
      await c.view(1440, 900, false);
      if (only === "lights") return;
    }

    // 3b. An edit in one Session, seen by another Session (the mixer is drawn on a canvas: the first strip's pixels).
    const session = apps.find((app) => app.name === "session");
    const strip = [250, 255, 82, 55]; // the first channel's S and M buttons, at 1440x900 (under the demo banner)
    const mixer = async (c) => {
      await c.view(1440, 900, false);
      await c.navigate(origins.session + "/demo");
      await c.until(`!!document.querySelector("[data-home-press=open-view]") || !!document.querySelector("[data-home-press=open-the-set]")`, 60000);
      await wait(1000);
      const hasMixer = `[...document.querySelectorAll("[data-home-pill] [data-home-tab]")].some((b) => b.dataset.homeTab === "Mixer")`;
      // Open, pressed again until the view is there (a press can land before the page listens).
      for (let i = 0; i < 20 && !(await c.js(hasMixer)); i++) {
        await c.press("[data-home-press=open-view]");
        await c.until(hasMixer, 1500);
      }
      if (!(await c.js(hasMixer))) console.log("     no Mixer tab; the pill:", await c.js(`JSON.stringify({ tabs: [...document.querySelectorAll("[data-home-pill] [data-home-tab]")].map((b) => b.dataset.homeTab), presses: [...document.querySelectorAll("[data-home-press]")].map((b) => b.dataset.homePress), said: document.querySelector("[data-said]")?.innerText })`));
      await c.js(`[...document.querySelectorAll("[data-home-pill] [data-home-tab]")].find((b) => b.dataset.homeTab === "Mixer")?.click()`);
      await c.until(`[...document.querySelectorAll("[data-session-view=Mixer] canvas")].some((c) => c.width > 0)`, 30000);
      if (process.env.DEBUG_MIXER) {
        const t0 = Date.now();
        for (const at of [3, 15, 40]) {
          await wait(Math.max(0, at * 1000 - (Date.now() - t0)));
          console.log(`     mixer +${at}s:`, await c.js(`JSON.stringify({ measuring: document.body.innerText.includes("measuring"), canvases: [...document.querySelectorAll("canvas")].map((k) => k.width + "x" + k.height), tab: document.querySelector("[data-home-pill] [data-home-on=page]")?.dataset.homeTab })`));
          await c.shot(`session-mixer-t${at}`);
        }
      }
      // The mixer paints once it has measured (a big session takes a while on a software renderer).
      // (its status line says "measuring…" for good, drawn or not: the strips are what to wait for)
      await wait(8000);
    };
    if (session && process.env.EDIT !== "0") {
      editors = { a: await browser("edit-a"), b: await browser("edit-b") };
      await mixer(editors.a);
      await mixer(editors.b);
      // What the sandbox's tree says of the first song's folder (names and hashes): it changes when a page saves.
      const folderOf = async () => (await fetch(`${origins.session}/demo/api/tree?space=${space}&path=${encodeURIComponent("Studio/Songs/DTLA Cinematic Intro")}`)).text();
      const treeBefore = await folderOf();
      const before = { a: await editors.a.clip(...strip), b: await editors.b.clip(...strip) };
      check("two Sessions on the same mixer see the same strip", before.a === before.b);
      await editors.a.shot("session-demo-mixer-before");
      const askedBefore = { a: editors.a.requests.length, b: editors.b.requests.length };
      await editors.a.click(291, 290); // M: mute (or unmute) the first channel
      await wait(2500);
      const afterA = await editors.a.clip(...strip);
      check("session A: the edit (a mute) changed its own strip", afterA !== before.a);
      let saved = false;
      for (let i = 0; i < 30 && !saved; i++) { saved = (await folderOf()) !== treeBefore; if (!saved) await wait(500); }
      check("session A's edit reached the sandbox's tree (saved as a guest)", saved);
      if (afterA === before.a) console.log("     (the click changed nothing: the check below would be vacuous)");
      const seen = afterA !== before.a && await (async () => {
        for (let i = 0; i < 40; i++) { if ((await editors.b.clip(...strip)) === afterA) return true; await wait(500); }
        return false;
      })();
      check("session B sees A's edit live", !!seen);
      const asked = (c, from) => c.requests.slice(from).filter((url) => !/sandbox\/status|\/otlp/.test(url)).map((url) => url.slice(0, 150));
      console.log("     A asked for, after the click:", JSON.stringify(asked(editors.a, askedBefore.a)));
      console.log("     B asked for, after the click:", JSON.stringify(asked(editors.b, askedBefore.b)));
      console.log("     B said:", JSON.stringify(editors.b.traces));
      if (!seen) {
        // A canvas that paints a frame late: a pointer move over it, then look again.
        await editors.b.page("Input.dispatchMouseEvent", { type: "mouseMoved", x: 700, y: 400 });
        await wait(1500);
        const nudged = (await editors.b.clip(...strip)) === afterA;
        console.log(`     (after a pointer move over B: ${nudged ? "B shows the edit" : "B still shows the original"})`);
        editors.c = await browser("edit-c");
        await mixer(editors.c);
        check("a Session opened now sees A's edit (it is in the shared layer)", (await editors.c.clip(...strip)) === afterA);
        await editors.c.shot("session-demo-mixer-edit-c");
      }
      await editors.a.shot("session-demo-mixer-edit-a");
      await editors.b.shot("session-demo-mixer-edit-b");
      check("no console errors through the edit", editors.a.errors.length === 0 && editors.b.errors.length === 0, [...editors.a.errors, ...editors.b.errors].slice(0, 3).join(" | "));
      editors.before = before;
    }

    // 4. After the reset every page is back to the original.
    if (process.env.RESET && !["edit", "lights"].includes(only)) {
      await lead.press("[data-home-press=play-song]"); // playing again, to be thrown away
      const stamps = {};
      for (const app of apps) {
        const c = clients[app.name];
        const on = await c.until(`document.querySelector("[data-demo-banner]")?.dataset.demoPlaying === "true"`, 15000);
        check(`${app.name}: playing again, before the reset`, !!on, on ? "" : `${await transport(c)} (lead ${await transport(lead)})`);
        stamps[app.name] = await c.js(`performance.timeOrigin`);
      }
      const s = await status(first);
      const wait_ms = Math.max(0, s.resets_at - s.now) + 12000;
      console.log(`     waiting ${(wait_ms / 1000).toFixed(0)} s for the reset…`);
      await wait(wait_ms);
      const after = await status(first);
      check("the node reset (epoch changed)", after.epoch > startedAt, `epoch ${startedAt} → ${after.epoch}`);
      for (const app of apps) {
        const c = clients[app.name];
        const back = await c.until(`performance.timeOrigin !== ${stamps[app.name]} && !document.querySelector("[data-opening]") && document.querySelector("[data-demo-banner]")?.dataset.demoPlaying === "false"`, 60000);
        check(`${app.name}: reloaded by itself and back to the original after the reset (not playing)`, !!back);
        await c.shot(`${app.name}-demo-after-reset`);
        check(`${app.name}: no console errors through the reset`, c.errors.length === 0, c.errors.slice(0, 3).join(" | "));
      }
      if (editors?.before) {
        // Reload by itself on a reset; whoever opens the mixer now finds the original.
        await mixer(editors.b);
        // Painted when the strip has as much in it as it had (a blank canvas is a few bytes).
        for (let i = 0; i < 90 && (await editors.b.clip(...strip)).length < editors.before.b.length * 0.5; i++) await wait(1000);
        const now = await editors.b.clip(...strip);
        check("after the reset the edit is gone (the mixer is the original again)", now === editors.before.b);
        await editors.b.shot("session-demo-mixer-after-reset");
      }
    }
  } finally {
    for (const c of [editors?.a, editors?.b, editors?.c]) await c?.close();
    for (const app of apps) await clients[app.name]?.close();
    for (const server of servers) server.close();
  }
  const failed = results.filter((r) => !r.passed);
  console.log(`\n${results.length - failed.length}/${results.length} checks passed`);
  process.exit(failed.length ? 1 : 0);
}

run().catch((why) => { console.error(why); process.exit(1); });
