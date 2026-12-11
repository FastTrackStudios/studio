// The web app's browser check: serves a `dx build`/`dx bundle` output,
// opens it in headless Chrome over the DevTools protocol, and walks Home,
// a setlist's Overview and Teams, Chart and Lyrics (following the song's
// position as it plays) and the Lights tab, at a phone's and a desktop's
// width. No npm: Node's own http server and WebSocket.
//
//   node tests/web/check.mjs <public dir> [screenshots dir]
//
// With DRIVE_NODE (a Drive node's URL, its tree seeded with the made-up
// library: tests/web/drive-fixture.sh), a pass over it too: /studio/api
// (HTTP and the /sync WebSocket) proxied to the node, the page opened from
// it, and a file changed on the node (DRIVE_PUT, a command that puts a
// file into a folder) followed live.
//
// Chrome: $CHROME, else Playwright's headless shell in ~/.cache.
import { spawn, execFileSync } from "node:child_process";
import { createServer, request as httpRequest } from "node:http";
import { connect as tcpConnect } from "node:net";
import { readFile, mkdir, writeFile, readdir, mkdtemp, rm, stat } from "node:fs/promises";
import { existsSync } from "node:fs";
import { join, extname, normalize } from "node:path";
import { homedir, tmpdir } from "node:os";

const root = process.argv[2];
const shots = process.argv[3] ?? join(tmpdir(), "studio-web-shots");
if (!root || !existsSync(join(root, "index.html"))) {
  console.error("usage: node tests/web/check.mjs <public dir with index.html> [shots dir]");
  process.exit(2);
}

async function chromePath() {
  if (process.env.CHROME) return process.env.CHROME;
  const cache = join(homedir(), ".cache/ms-playwright");
  for (const dir of (await readdir(cache)).sort().reverse()) {
    const path = join(cache, dir, "chrome-headless-shell-linux64/chrome-headless-shell");
    if (existsSync(path)) return path;
  }
  throw new Error("no headless Chrome: set CHROME");
}

const types = {
  ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm",
  ".css": "text/css", ".json": "application/json", ".svg": "image/svg+xml",
  ".png": "image/png", ".woff2": "font/woff2", ".ttf": "font/ttf",
};

// What the stub Drive says: `null`, no config.json (the made-up library);
// else a config.json and an `/orgs` with nobody signed in.
let drive = null;
// A Drive node /studio/api is proxied to (DRIVE_NODE), when that pass runs.
let driveNode = null;

// The bundle as a static site under /studio/ (its base path); any path
// that isn't a file is the app (a share link's /studio/s/<org>/<token>).
function serve() {
  const server = createServer(async (req, res) => {
    const url = new URL(req.url, "http://x");
    if (driveNode && url.pathname === "/studio/config.json") {
      return res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ drive: "/studio/api" }));
    }
    if (driveNode && url.pathname.startsWith("/studio/api/")) {
      // The node's routes at its root (an older node has no --api-at).
      const target = new URL(url.pathname.replace(/^\/studio\/api/, "") + url.search, driveNode);
      const headers = { ...req.headers, host: target.host };
      const upstream = httpRequest(target, { method: req.method, headers }, (answer) => {
        res.writeHead(answer.statusCode, { ...answer.headers, "cross-origin-resource-policy": "same-origin" });
        answer.pipe(res);
      });
      upstream.on("error", () => res.writeHead(502).end());
      return req.pipe(upstream);
    }
    if (drive && url.pathname === "/studio/config.json") {
      return res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ drive: "/studio/api" }));
    }
    if (drive && url.pathname === "/studio/api/orgs") {
      return res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify(drive.orgs));
    }
    const path = normalize(decodeURIComponent(url.pathname).replace(/^\/studio/, "")).replace(/^(\.\.[/\\])+/, "");
    let file = join(root, path);
    if (!existsSync(file) || path.endsWith("/")) file = join(root, "index.html");
    try {
      const body = await readFile(file);
      res.writeHead(200, {
        "content-type": types[extname(file)] ?? "application/octet-stream",
        "cross-origin-opener-policy": "same-origin",
        "cross-origin-embedder-policy": "require-corp",
      });
      res.end(body);
    } catch {
      res.writeHead(404).end();
    }
  });
  // /studio/api/sync: the WebSocket handed to the node as it came.
  server.on("upgrade", (req, socket, head) => {
    if (!driveNode || !req.url.startsWith("/studio/api/")) return socket.destroy();
    const target = new URL(driveNode);
    const upstream = tcpConnect(Number(target.port), target.hostname, () => {
      const path = req.url.replace(/^\/studio\/api/, "");
      const lines = [`${req.method} ${path} HTTP/1.1`];
      for (let n = 0; n < req.rawHeaders.length; n += 2) {
        const [name, value] = [req.rawHeaders[n], req.rawHeaders[n + 1]];
        lines.push(`${name}: ${/^host$/i.test(name) ? target.host : value}`);
      }
      upstream.write(lines.join("\r\n") + "\r\n\r\n");
      if (head.length) upstream.write(head);
      upstream.pipe(socket);
      socket.pipe(upstream);
    });
    upstream.on("error", () => socket.destroy());
    socket.on("error", () => upstream.destroy());
  });
  return new Promise((ok) => server.listen(0, "127.0.0.1", () => ok(server)));
}

// One DevTools connection, one page, its session.
async function browser() {
  const profile = await mkdtemp(join(tmpdir(), "studio-web-chrome-"));
  const chrome = spawn(await chromePath(), [
    "--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`,
    "--no-first-run", "--enable-unsafe-webgpu", "--use-angle=swiftshader",
    // WebGPU on SwiftShader's Vulkan: without these Dawn loses the device
    // after a frame or two ("A valid external Instance reference no longer
    // exists") and Ignition's stage stops drawing.
    "--enable-features=Vulkan", "--use-vulkan=swiftshader", "--enable-unsafe-swiftshader", "--hide-scrollbars",
    // Signal's Load: a made-up microphone, allowed, and audio that starts unasked.
    "--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream", "--autoplay-policy=no-user-gesture-required",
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
  const logs = [];
  globalThis.pageLogs = logs;
  const paused = [];
  socket.addEventListener("message", ({ data }) => {
    const message = JSON.parse(data);
    if (message.id && waiting.has(message.id)) {
      const { ok, fail } = waiting.get(message.id);
      waiting.delete(message.id);
      message.error ? fail(new Error(message.error.message)) : ok(message.result);
    } else if (message.method === "Fetch.requestPaused") {
      paused.push(message.params);
    } else if (message.method === "Runtime.exceptionThrown") {
      logs.push("exception: " + (message.params.exceptionDetails.exception?.description ?? message.params.exceptionDetails.text));
    } else if (message.method === "Runtime.consoleAPICalled" && (message.params.type === "error" || message.params.type === "warning" || /panick/.test(JSON.stringify(message.params.args)))) {
      logs.push("console.error: " + message.params.args.map((a) => a.value ?? a.description).join(" ").slice(0, 600));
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
  const close = async () => {
    try { await send("Browser.close"); } catch {}
    socket.close();
    await new Promise((ok) => { if (chrome.exitCode !== null) ok(); else chrome.once("exit", ok); setTimeout(ok, 3000); });
    if (chrome.exitCode === null) chrome.kill("SIGKILL");
    await rm(profile, { recursive: true, force: true });
  };
  return { page, logs, paused, close };
}

const results = [];
function check(name, passed, detail = "") {
  results.push({ name, passed, detail });
  console.log(`${passed ? "ok  " : "FAIL"} ${name}${detail ? " — " + detail : ""}`);
  // CHECK_STOP=1: stop at the first failure with what the page said.
  if (!passed && process.env.CHECK_STOP) {
    for (const line of (globalThis.pageLogs ?? []).filter((l) => !/Unknown glyphs/.test(l)).slice(-15)) console.log("  page " + line.slice(0, 900));
    process.exit(1);
  }
}

async function run() {
  await mkdir(shots, { recursive: true });
  const server = await serve();
  const base = `http://127.0.0.1:${server.address().port}`;
  const { page, logs, paused, close } = await browser();
  const js = async (expression) => {
    const { result, exceptionDetails } = await page("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  };
  const until = async (expression, ms = 15000) => {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      try { const value = await js(expression); if (value) return value; } catch {}
      await new Promise((ok) => setTimeout(ok, 150));
    }
    return null;
  };
  const wait = (ms) => new Promise((ok) => setTimeout(ok, ms));
  const shot = async (name) => {
    const { data } = await page("Page.captureScreenshot", { format: "png" });
    await writeFile(join(shots, name + ".png"), Buffer.from(data, "base64"));
  };
  const open = async (query, width, height) => {
    await page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: width < 600 });
    await page("Page.navigate", { url: `${base}/studio/${query}` });
    return until(`document.querySelector("[data-studio-web]") || document.querySelector("[data-opening-failed]") || document.querySelector("[data-sign-in]")`, 60000)
      .then(() => until(`!document.querySelector("[data-opening]")`, 60000));
  };
  const text = () => js(`document.body.innerText`);
  const press = (selector) => js(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  const at = () => js(`parseFloat(document.querySelector("[data-home-lyrics]")?.dataset.at ?? "NaN")`);
  // The page's split chunks fetched so far: every .wasm under assets/ but
  // the first download's own (`*_bg-*.wasm`). The engine's and Signal's
  // modules are served elsewhere (engine/, signal/).
  const chunks = () => js(`performance.getEntriesByType("resource").map((e) => new URL(e.name).pathname).filter((p) => /\\/assets\\/.*\\.wasm$/.test(p) && !/_bg-/.test(p)).map((p) => p.split("/").pop())`);
  const split = await (async () => { try { return (await readdir(join(root, "assets"))).some((f) => f.endsWith(".wasm") && !/_bg-/.test(f)); } catch { return false; } })();
  // Each tab set's chunk holds its code: a split that moves nothing still
  // loads (an empty chunk), so the files the page's JS names are weighed.
  // A chunk under 100 KB means its code stayed in the first download.
  if (split) {
    const index = await readFile(join(root, "index.html"), "utf8");
    const glue = index.match(/studio-web-dxh[0-9a-f]+\.js/)?.[0];
    const named = glue ? [...new Set((await readFile(join(root, "assets", glue), "utf8")).match(/module_\d+_\w+?_entry-dxh[0-9a-f]+\.wasm/g) ?? [])] : [];
    for (const file of named) {
      const bytes = (await stat(join(root, "assets", file))).size;
      check(`the ${file.replace(/^module_\d+_|_entry-.*$/g, "")} chunk holds its code`, bytes > 100_000, `${Math.round(bytes / 1024)} KB`);
    }
    check("the page names its chunks", named.length >= 3, named.join(", "));
  }

  try {
    for (const [label, width, height] of [["phone", 390, 844], ["desktop", 1440, 900]]) {
      const t0 = Date.now();
      await open("?fixture", width, height);
      const failed = await js(`document.querySelector("[data-opening-failed]")?.textContent ?? ""`);
      check(`${label}: opens`, !failed, failed || `${Date.now() - t0} ms`);
      check(`${label}: Home lists the set`, (await until(`document.body.innerText.includes("Sunday Morning")`)) === true);
      if (split) {
        const fetched = await chunks();
        check(`${label}: Home fetches no split chunk`, fetched.length === 0, fetched.join(", ") || "none");
      }
      await shot(`${label}-home`);

      await open("?fixture&setlist=Sunday%20Morning", width, height);
      const overview = await until(`document.body.innerText.includes("Sunday Morning") && document.body.innerText`);
      check(`${label}: Overview shows the songs`, !!overview && /Amazing|Grace|Holy|Morning/i.test(overview), overview ? overview.slice(0, 120).replace(/\s+/g, " ") : "nothing");
      await shot(`${label}-overview`);

      await open("?fixture&setlist=Sunday%20Morning&tab=teams", width, height);
      check(`${label}: Teams shows the people`, (await until(`document.body.innerText.includes("Ava Reed")`)) === true);
      await shot(`${label}-teams`);

      await open("?fixture&setlist=Sunday%20Morning&tab=chart&song=2", width, height);
      const pages = await until(`document.querySelectorAll("[data-page] svg").length`, 30000);
      check(`${label}: Chart engraves its pages`, pages > 0, `${pages ?? 0} page(s)`);
      const seen = await js(`(() => {
        const page = document.querySelector("[data-page]");
        const chain = [];
        for (let el = page; el && chain.length < 8; el = el.parentElement) {
          const r = el.getBoundingClientRect();
          chain.push(el.tagName.toLowerCase() + (el.className ? "." + String(el.className).split(" ")[0] : "") + " " + Math.round(r.x) + "," + Math.round(r.y) + " " + Math.round(r.width) + "x" + Math.round(r.height));
        }
        const svg = page?.querySelector("svg")?.getBoundingClientRect();
        // What paints at the page's middle: the page itself, not something over it.
        const x = svg ? Math.min(innerWidth - 1, svg.left + svg.width / 2) : 0, y = svg ? Math.min(innerHeight - 1, Math.max(0, svg.top) + 40) : 0;
        const top = document.elementFromPoint(x, y);
        const hidden = [];
        for (let el = page; el; el = el.parentElement) {
          const css = getComputedStyle(el);
          if (parseFloat(css.opacity) < 0.1 || css.visibility !== "visible" || css.display === "none") hidden.push(el.tagName + "." + el.className + " opacity " + css.opacity + " " + css.visibility + " " + css.display);
        }
        // The chart's own layers over its page (the press layer, the lit bar) count as it.
        const chart = page?.closest("[data-home-chart]");
        const inside = !!top && !!chart && chart.contains(top);
        return { visible: !!svg && svg.width > 100 && svg.height > 100 && svg.top < innerHeight && svg.bottom > 0 && inside && !hidden.length,
          chain: chain.join(" < ") + " | at middle: " + (top ? top.tagName + "." + top.className + JSON.stringify(Object.assign({}, top.dataset)) : "none") + " | hidden: " + hidden.join("; ") };
      })()`);
      check(`${label}: Chart's page is on screen`, seen.visible, seen.chain);
      check(`${label}: Chart has its transport`, (await js(`!!document.querySelector("[data-home-press=play-song]")`)) === true);
      if (split) {
        const fetched = await chunks();
        check(`${label}: Chart fetches no split chunk`, fetched.length === 0, fetched.join(", ") || "none");
      }
      await shot(`${label}-chart`);
      await press("[data-home-press=play-song]");
      const lit = await until(`!!document.querySelector("[data-overlay=notation-playing]")`, 8000);
      check(`${label}: playing lights the bar`, lit === true);
      await wait(1500);
      await shot(`${label}-chart-playing`);
      await press("[data-home-press=play-song]");

      await open("?fixture&setlist=Sunday%20Morning&tab=lyrics&song=2", width, height);
      const lyrics = await until(`!!document.querySelector("[data-home-lyrics]")`, 15000);
      check(`${label}: Lyrics shows`, lyrics === true);
      const before = await at();
      await press("[data-home-press=play-song]");
      await wait(2500);
      const after = await at();
      check(`${label}: Lyrics follows the song as it plays`, after > before + 1.5, `at ${before} → ${after}`);
      const guided = await js(`(() => { const el = document.querySelector("[data-home-press=guide]") ?? [...document.querySelectorAll("button")].find(b => /guide/i.test(b.getAttribute("aria-label") ?? b.title ?? "")); if (!el) return "none"; const was = el.getAttribute("aria-pressed"); el.click(); return was; })()`);
      const nowGuide = await until(`document.querySelector("[aria-pressed=true]") && "on"`, 3000);
      check(`${label}: the Guide round button toggles`, guided !== "none" && nowGuide === "on", `was ${guided}`);
      const pre = await at();
      await press("[data-home-press=section-forward]");
      await wait(400);
      const post = await at();
      check(`${label}: section-forward seeks`, post > pre + 0.5, `at ${pre} → ${post}`);
      await press("[data-home-press=play-song]");
      await wait(300);
      const paused = await at();
      await wait(1200);
      check(`${label}: pausing holds the place`, Math.abs((await at()) - paused) < 0.25, `at ${paused}`);
      await shot(`${label}-lyrics`);

      await open("s/made-up/sunday-view?fixture", width, height);
      const shared = await until(`document.querySelector("[data-note]")?.innerText`, 15000);
      check(`${label}: a share link opens its set`, /shared with you · view only/.test(shared ?? "") && (await text()).includes("Paper Boats"), shared ?? "no note");
      await shot(`${label}-shared`);

      await open("?fixture&setlist=Sunday%20Morning&tab=ignition&song=2", width, height);
      const lights = await until(`!!document.querySelector("iframe, canvas, [data-home-lights], [data-lights]")`, 15000);
      check(`${label}: Lights tab renders`, lights === true);
      if (split) check(`${label}: Ignition's chunk loads when its tab opens`, (await until(`document.documentElement.hasAttribute("data-chunk-ignition")`, 15000)) === true, (await chunks()).join(", "));
      // Ignition's stage: its own page in a frame (Bevy on WebGPU); it says
      // what it drew on its host element. Needs --enable-unsafe-webgpu.
      const host = `document.getElementById("ignition-stage-frame")?.contentDocument?.getElementById("ignition-stage-host")`;
      const stage = await until(`(() => { const h = ${host}; const s = h?.dataset.stage; return (s === "drawn" || s?.startsWith("failed")) && { ...h.dataset }; })()`, 120000);
      // It goes on drawing (a lost device stops at the first pictures).
      const later = stage?.stage === "drawn" ? await until(`(() => { const n = +${host}?.dataset.pictures; return n >= ${+stage.pictures + 3} && n; })()`, 30000) : null;
      check(`${label}: the stage draws, and goes on`, !!later, stage ? `${stage.stage}, ${stage.pictures} → ${later ?? "stuck"} picture(s)` : "no stage");
      check(`${label}: the song's show lights it`, stage?.fed === "show" && +stage.lit > 0, stage ? `${stage.fed}, ${stage.lit} channel(s) up` : "");
      await wait(1500);
      await shot(`${label}-lights`);
      // Frames the host posts (this page's Ignition) light it instead.
      // Posted on an interval: the stage reads them on its next animation
      // frame, late on a software GPU.
      await js(`(() => {
        const frame = document.getElementById("ignition-stage-frame");
        const wire = new Uint8Array(514); wire[0] = 1; wire.fill(255, 2);
        window.__posting = setInterval(() => frame.contentWindow.postMessage(wire.buffer.slice(0), "*"), 50);
      })()`);
      const fed = await until(`(() => { const d = ${host}?.dataset; return d?.fed === "engine" && +d.lit >= 512 && { ...d }; })()`, 15000)
        ?? await js(`({ ...${host}?.dataset })`);
      await js(`clearInterval(window.__posting)`);
      check(`${label}: the host's frames light it`, fed?.fed === "engine" && +fed.lit >= 512, fed ? `${fed.fed}, ${fed.lit} channel(s) up` : "");
      // Ignition's engine in the stage's page (the desk, the busk, the
      // effect library's Luau on wasm): a busk press makes it, and it lights
      // the stage once the host's frames have run out.
      await wait(2500);
      await js(`document.getElementById("ignition-stage-frame").contentWindow.postMessage({ busk: { Hold: "BlueOut" } }, "*")`);
      const busked = await until(`(() => { const d = ${host}?.dataset; return d?.ignition && (d.ignition.startsWith("failed") || (d.fed === "engine" && +d.lit > 0 && +d.lit < 512)) && { ...d }; })()`, 60000)
        ?? await js(`({ ...${host}?.dataset })`);
      check(`${label}: Ignition's busk lights it (desk, busk and Luau in the page)`, busked?.ignition?.startsWith("ready") && busked.fed === "engine" && +busked.lit > 0, busked ? `${busked.ignition}; ${busked.fed}, ${busked.lit} channel(s) up` : "");
      await wait(1500);
      await shot(`${label}-ignition`);

      for (const [tab, view] of [["session", "Arrangement"], ["mixer", "Mixer"]]) {
        await open(`?fixture&setlist=Sunday%20Morning&tab=${tab}&song=2`, width, height);
        const painted = await until(`(() => { const canvases = [...document.querySelectorAll("[data-session-view=${view}] canvas")]; return canvases.length && canvases.some((c) => c.width > 0 && c.height > 0) && canvases.length; })()`, 20000);
        check(`${label}: ${tab}: the desktop's ${view.toLowerCase()} paints`, !!painted, `${painted ?? 0} canvas(es)`);
        if (split) check(`${label}: ${tab}: the Session chunk loads when its tab opens`, (await js(`document.documentElement.hasAttribute("data-chunk-session")`)) === true, (await chunks()).join(", "));
        await wait(800);
        await shot(`${label}-${tab}`);
      }

      await open("?fixture&setlist=Sunday%20Morning&tab=signal", width, height);
      const row = await until(`document.querySelector("[data-signal-rig-row]")?.dataset.signalRigRow`, 15000);
      check(`${label}: Signal's tab shows the profile, a controller`, row === "controller", row ?? "no rig row");
      if (split) check(`${label}: Signal's chunk loads when its tab opens`, (await js(`document.documentElement.hasAttribute("data-chunk-signal")`)) === true, (await chunks()).join(", "));
      await shot(`${label}-signal`);
      if (label === "desktop") {
        const pressed = await press("[data-signal-load]");
        if (!pressed) console.log("  no Load button");
        const loaded = await until(`document.querySelector("[data-signal-rig-row]")?.dataset.signalRigRow === "loaded" || document.querySelector("[data-signal-live=unavailable]")?.innerText`, 30000);
        const rowNow = await js(`(document.querySelector("[data-signal-rig-row]")?.innerText ?? "no row").replace(/\\s+/g, " ")`);
        check("Signal's Load starts the rig in this page's worklet", loaded === true, loaded === null ? rowNow : String(loaded));
        await shot("desktop-signal-loaded");
        await press("[data-signal-unload]");
        check("Unload stops it", (await until(`document.querySelector("[data-signal-rig-row]")?.dataset.signalRigRow === "controller"`, 5000)) === true);
      }
    }
    // The Session page's mode switch: Control by default, Full on a press.
    await open("?fixture&setlist=Sunday%20Morning&tab=session&song=2", 1440, 900);
    const shown = await until(`document.querySelector("[data-mode-switch]")?.dataset.modeSwitch`, 20000);
    check("Session shows the mode switch, Control by default", shown === "control", shown ?? "no switch");
    await press("[data-mode-switch] [data-mode=full]");
    const switched = await until(`document.querySelector("[data-studio-web]")?.dataset.mode === "full" && document.querySelector("[data-mode-switch] [data-mode=full]")?.getAttribute("aria-pressed")`, 15000);
    check("the switch moves the page to Full", switched === "true", String(switched) + " " + (await js(`JSON.stringify({ root: document.querySelector("[data-studio-web]")?.dataset.mode, buttons: [...document.querySelectorAll("[data-mode-switch] button")].map((b) => b.dataset.mode + ":" + b.getAttribute("aria-pressed")), shown: document.querySelector("[data-mode-switch]")?.dataset.modeSwitch })`)));
    await press("[data-mode-switch] [data-mode=full]");
    check("a tap on the mode shown opens its settings", (await until(`!!document.querySelector("[data-mode-setting=detached]")`, 3000)) === true);
    await shot("desktop-session-mode");

    // Signal in a mode that hears: Load opens the engine and mounts the rig in it.
    await open("?fixture&mode=full&setlist=Sunday%20Morning&tab=signal", 1440, 900);
    await until(`!!document.querySelector("[data-signal-load]")`, 20000);
    await press("[data-signal-load]");
    const mounted = await until(`document.documentElement.dataset.signalMounted || (document.documentElement.dataset.engine ?? "").startsWith("failed") && document.documentElement.dataset.engine`, 30000);
    check("Full: Signal's rig plays through the engine (mounted on input 2)", mounted === "2", String(mounted));
    check("Full: Load opened the engine", (await js(`document.documentElement.dataset.engine`)) === "open");
    await press("[data-signal-unload]");

    // The engine: a mode that hears opens it on Play; its clock is where the set is.
    await open("?fixture&mode=full&setlist=Sunday%20Morning&tab=lyrics&song=2", 1440, 900);
    check("Control fetches no engine", (await js(`!document.documentElement.dataset.engine`)) === true);
    const was = await at();
    await press("[data-home-press=play-song]");
    const engine = await until(`document.documentElement.dataset.engine`, 30000);
    check("Full: Play opens the web audio engine", engine === "open", engine ?? "nothing");
    await wait(2500);
    const now = await at();
    check("Full: Lyrics follows the engine's clock", now > was + 1.5, `at ${was} → ${now}`);
    await press("[data-home-press=play-song]");

    drive = { orgs: { signed_in: false, auth: { issuer: "https://auth.example", client_id: "drive" }, orgs: [], default: "" } };
    await open("", 390, 844);
    const button = await until(`document.querySelector("[data-sign-in] button")?.innerText`, 15000);
    check("Drive with nobody signed in: the Sign in page", button === "Sign in", button ?? "none");
    await page("Fetch.enable", { patterns: [{ urlPattern: "https://auth.example/*" }] });
    await js(`document.querySelector("[data-sign-in] button").click()`);
    const end = Date.now() + 5000;
    while (!paused.length && Date.now() < end) await wait(100);
    const asked = paused[0]?.request.url ?? "";
    if (paused[0]) await page("Fetch.failRequest", { requestId: paused[0].requestId, errorReason: "Aborted" });
    await page("Fetch.disable");
    const wanted = new URL(asked || "about:blank");
    const pkce = wanted.pathname === "/oauth2/authorize" && wanted.searchParams.get("client_id") === "drive" && wanted.searchParams.get("code_challenge_method") === "S256"
      && wanted.searchParams.get("redirect_uri") === `${base}/studio/auth/callback` && (wanted.searchParams.get("code_challenge") ?? "").length === 43;
    check("Sign in goes to the issuer with PKCE, back to /studio/auth/callback", pkce, asked.slice(0, 160));
    drive = null;

    if (process.env.DRIVE_NODE) {
      driveNode = process.env.DRIVE_NODE;
      await open("", 1440, 900);
      const failed = await js(`document.querySelector("[data-opening-failed]")?.textContent ?? ""`);
      check("Drive node: the page opens from it", !failed, failed);
      check("Drive node: Home lists its set", (await until(`document.body.innerText.includes("Sunday Morning")`, 20000)) === true);
      await shot("drive-home");
      // Another device puts a setlist on Drive: the page shows it, unasked.
      const put = (process.env.DRIVE_PUT ?? "").split(" ").filter(Boolean);
      if (put.length) {
        const dir = await mkdtemp(join(tmpdir(), "studio-web-put-"));
        const file = join(dir, "Evening Prayer.setlist");
        await writeFile(file, "# Evening Prayer\n\n../Songs/Paper Boats\n");
        // Its /sync is live before the change (the subscription primed).
        await wait(3000);
        execFileSync(put[0], [...put.slice(1), file, "Studio/Setlists"], { stdio: "ignore" });
        const live = await until(`document.body.innerText.includes("Evening Prayer")`, 30000);
        check("Drive node: a setlist another device puts shows up live (over /sync)", live === true);
        await shot("drive-home-live");
        await rm(dir, { recursive: true, force: true });
      }
      driveNode = null;
    }
  } finally {
    for (const line of logs.filter((l) => !l.startsWith("exception: RuntimeError: unreachable")).slice(0, 12)) console.log("  page " + line);
    await close();
    server.close();
  }
  const failed = results.filter((r) => !r.passed).length;
  console.log(`\n${results.length - failed}/${results.length} passed; screenshots in ${shots}`);
  process.exit(failed ? 1 : 0);
}

run().catch((error) => { console.error(error); process.exit(1); });
