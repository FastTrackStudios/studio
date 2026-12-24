// FastTrackStudio's web build in headless Chrome (docs/apps.md,
// "FastTrackStudio"): the bundle served at the root of its own origin, as
// app.fasttrackstudio.app is (no landing: `/` is the app), opened on the
// made-up library at a desktop's and a phone's width. Home lists the sets;
// a set opens on its songs; Lineup and Send show; Send's "See theirs"
// opens a musician's page; a chart there is engraved; Play opens the song
// on Chart; "Open in" names Session, Signal and Ignition with the set. The
// console must stay free of errors. Screenshots go to the shots folder.
//
//   node tests/web/hub-check.mjs <public dir> [shots dir]
//   HUB_LIVE=https://app.fasttrackstudio.app node tests/web/hub-check.mjs - [shots dir]

import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { readFile, mkdir, writeFile, readdir, mkdtemp, rm } from "node:fs/promises";
import { existsSync } from "node:fs";
import { join, extname, normalize } from "node:path";
import { homedir, tmpdir } from "node:os";

const root = process.argv[2];
const live = process.env.HUB_LIVE ?? "";
const shots = process.argv[3] ?? join(tmpdir(), "hub-web-shots");
const imported = import.meta.url !== `file://${process.argv[1]}`;
if (!imported && !root && !live) {
  console.error("usage: node tests/web/hub-check.mjs <public dir> [shots dir]");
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
  ".png": "image/png", ".woff2": "font/woff2", ".ttf": "font/ttf", ".wav": "audio/wav",
};

// The bundle at an origin's root: a file is that file, a file that isn't
// there under assets/ or engine/ is a 404, any other path is the app.
//
// `before(req, res, url, headers)` may answer a request first (a config.json, a
// proxy to a Drive node) and say so by returning true.
export function serve(dir, before) {
  const server = createServer(async (req, res) => {
    const url = new URL(req.url, "http://x");
    const headers = { "cross-origin-opener-policy": "same-origin", "cross-origin-embedder-policy": "require-corp" };
    if (before?.(req, res, url, headers)) return;
    const path = normalize(decodeURIComponent(url.pathname)).replace(/^(\.\.[/\\])+/, "");
    if (path === "/config.json") return res.writeHead(404, headers).end();
    let file = join(dir, path);
    if (!existsSync(file) || path.endsWith("/")) {
      if (["/assets/", "/engine/"].some((folder) => path.startsWith(folder))) return res.writeHead(404, headers).end();
      file = join(dir, "index.html");
    }
    try {
      const body = await readFile(file);
      res.writeHead(200, { ...headers, "content-type": types[extname(file)] ?? "application/octet-stream" }).end(body);
    } catch {
      res.writeHead(404, headers).end();
    }
  });
  return new Promise((ok) => server.listen(0, "127.0.0.1", () => ok(server)));
}

// The browsers still open: killed with this process, also when it is stopped (a timeout, Ctrl+C).
const running = new Set();
process.on("exit", () => running.forEach((chrome) => chrome.kill("SIGKILL")));
for (const [signal, code] of [["SIGTERM", 143], ["SIGINT", 130], ["SIGHUP", 129]]) process.on(signal, () => process.exit(code));

// `flags`: more of Chrome's own.
export async function browser(flags = []) {
  const profile = await mkdtemp(join(tmpdir(), "hub-web-chrome-"));
  const chrome = spawn(await chromePath(), [
    "--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run",
    "--hide-scrollbars", "--autoplay-policy=no-user-gesture-required", "--use-angle=swiftshader", ...flags,
  ], { stdio: ["ignore", "ignore", "pipe"] });
  running.add(chrome);
  chrome.once("exit", () => running.delete(chrome));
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
      const said = message.params.args.map((a) => a.value ?? a.description).join(" ").slice(0, 600);
      if (message.params.type === "error" || /panick/.test(said)) errors.push("console.error: " + said);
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
    // A page with changes not kept asks before it closes, and Chrome then never answers.
    await Promise.race([send("Browser.close").catch(() => {}), new Promise((ok) => setTimeout(ok, 2000))]);
    socket.close();
    await new Promise((ok) => { if (chrome.exitCode !== null) ok(); else chrome.once("exit", ok); setTimeout(ok, 3000); });
    if (chrome.exitCode === null) chrome.kill("SIGKILL");
    await rm(profile, { recursive: true, force: true });
  };
  return { page, errors, close };
}

export const results = [];
export function check(name, passed, detail = "") {
  results.push({ name, passed });
  console.log(`${passed ? "ok  " : "FAIL"} ${name}${detail ? " — " + detail : ""}`);
}

async function run() {
  await mkdir(shots, { recursive: true });
  const server = live ? null : await serve(root);
  const origin = live || `http://127.0.0.1:${server.address().port}`;
  const { page, errors, close } = await browser();
  const evaluate = async (expression) => (await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result.value;
  const until = async (expression, ms = 30000) => {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      if (await evaluate(`!!(${expression})`)) return true;
      await new Promise((ok) => setTimeout(ok, 150));
    }
    return false;
  };
  const click = (selector) => evaluate(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) return false; e.click(); return true; })()`);
  const shot = async (name) => {
    const { data } = await page("Page.captureScreenshot", { format: "png" });
    await writeFile(join(shots, `${name}.png`), Buffer.from(data, "base64"));
  };
  const sizes = [
    { name: "desktop", width: 1440, height: 900, mobile: false, scale: 1 },
    { name: "phone", width: 390, height: 844, mobile: true, scale: 3 },
  ];
  for (const size of sizes) {
    await page("Emulation.setDeviceMetricsOverride", { width: size.width, height: size.height, deviceScaleFactor: size.scale, mobile: size.mobile });
    const at = (what) => `${size.name}: ${what}`;
    await page("Page.navigate", { url: `${origin}/home?fixture` });
    check(at("Home lists the sets"), await until(`document.querySelector("[data-fts-home] [data-fts-set]")`, 60000));
    await shot(`${size.name}-home`);
    await click("[data-fts-home] [data-fts-set]");
    check(at("a set opens on its songs"), await until(`document.querySelector("[data-fts-coordinate] [data-fts-row]")`));
    check(at("the address names the set"), /^\/setlists\/[^/]+$/.test(await evaluate("location.pathname")), await evaluate("location.pathname"));
    await shot(`${size.name}-songs`);
    const openIn = await evaluate(`[...document.querySelectorAll("[data-fts-open]")].map((a) => a.dataset.ftsOpen + " " + a.href)`);
    check(at("Open in names the three apps with the set"), openIn.length === 3 && openIn.every((line) => /https:\/\/(session|signal|ignition)\.fasttrackstudio\.app\/setlists\/[^?]+\?org=/.test(line.split(" ")[1])), openIn.join(" | "));
    await click(`[data-fts-tab="Lineup"]`);
    check(at("Lineup shows"), await until(`document.querySelector("[data-fts-lineup]")`));
    await shot(`${size.name}-lineup`);
    await click(`[data-fts-tab="Send"]`);
    check(at("Send lists each person and everyone"), await until(`document.querySelectorAll("[data-fts-send] [data-fts-link]").length >= 2`));
    await shot(`${size.name}-send`);
    await click(`[data-fts-send] [data-fts-preview]`);
    check(at("a musician's page lists the songs"), await until(`document.querySelectorAll("[data-fts-mine] [data-fts-song]").length > 0`));
    check(at("each song has its master rhythm chart"), await until(`[...document.querySelectorAll("[data-fts-mine] [data-fts-song]")].every((s) => s.querySelector('[data-fts-chart="Master Rhythm"]:not([disabled])'))`));
    await shot(`${size.name}-mine`);
    await click(`[data-fts-mine] [data-fts-chart]`);
    check(at("the chart is engraved, and fills the page"), await until(`[...document.querySelectorAll("[data-fts-sheet-page] svg")].some((svg) => svg.getBoundingClientRect().height > 300)`, 45000));
    check(at("the chart has a PDF button"), await evaluate(`!!document.querySelector("[data-fts-pdf]")`));
    await shot(`${size.name}-sheet`);
    await click(`[data-fts-sheet] [data-fts-back]`);
    check(at("back to the musician's page"), await until(`document.querySelector("[data-fts-mine]")`));
    await click(`[data-fts-mine] [data-fts-play]`);
    check(at("Play opens the song on Chart"), await until(`document.querySelector("[data-fts-play-page] [data-home-chart] svg")`, 45000));
    check(at("Play has a way back to the set, on top"), await evaluate(`(() => { const b = document.querySelector("[data-fts-play-page] [data-fts-back]"); if (!b) return false; const r = b.getBoundingClientRect(); return r.width > 0 && document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)?.closest("[data-fts-back]") === b; })()`));
    await shot(`${size.name}-play`);
    await click(`[data-fts-play-page] [data-fts-back]`);
    check(at("back from Play to the musician's page"), await until(`document.querySelector("[data-fts-mine]")`));
  }
  check("the console has no errors", errors.length === 0, errors.slice(0, 5).join(" | "));
  await close();
  server?.close();
  const failed = results.filter((r) => !r.passed).length;
  console.log(`${results.length - failed}/${results.length} passed; shots in ${shots}`);
  process.exit(failed ? 1 : 0);
}

if (!imported) {
  run().catch((error) => {
    console.error(error);
    process.exit(1);
  });
}
