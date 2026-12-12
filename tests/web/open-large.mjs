// Opening a big library (docs/apps.md, "Deploying"): one app's bundle at the
// root of an origin, its Drive a node holding a library the size of a real
// one (tests/web/scale-library.sh: tens of thousands of folders under Studio/,
// the bulk of them sample libraries and a song's Media, Backups and Peaks),
// `/studio/api` proxied to that node (HTTP and the /sync WebSocket) as the
// deploy does. The page opens on /home: it must reach the set's Overview in
// time, by a bounded number of requests, a bounded number at once, with no
// console errors and no splash left over.
//
//   node tests/web/open-large.mjs <public dir> <node url> [shots dir] [label]
//   LIVE_ORIGIN=https://ignition.fasttrackstudio.app SESSION_CONFIG=<a `drive` device's config.json> \
//     node tests/web/open-large.mjs - - [shots dir] [label]
//
// The second form is a deployed site and a real signed-in session: the page's
// own sign-in (`localStorage["drive:auth"]`) is filled from the device's session
// (`drive --dir D sign-in`, approved by its person), read here and never printed.
//
// Env: OPEN_BUDGET_MS (default 20000), MAX_TREE_REQUESTS (default 400),
// MAX_IN_FLIGHT (default 24). Chrome: $CHROME, else Playwright's headless shell.
import { spawn } from "node:child_process";
import { createServer, request as httpRequest } from "node:http";
import { connect } from "node:net";
import { readFile, mkdir, writeFile, readdir, mkdtemp, rm } from "node:fs/promises";
import { existsSync } from "node:fs";
import { join, extname, normalize } from "node:path";
import { homedir, tmpdir } from "node:os";

const [publicDir, nodeUrl, shots = join(tmpdir(), "open-large-shots"), label = "app"] = process.argv.slice(2);
const liveOrigin = process.env.LIVE_ORIGIN?.replace(/\/$/, "");
if (!liveOrigin && (!publicDir || !nodeUrl || publicDir === "-")) {
  console.error("usage: node tests/web/open-large.mjs <public dir> <node url> [shots dir] [label]   (or LIVE_ORIGIN=… SESSION_CONFIG=…)");
  process.exit(2);
}
const budget = Number(process.env.OPEN_BUDGET_MS ?? 20000);
const maxTree = Number(process.env.MAX_TREE_REQUESTS ?? 400);
const maxInFlight = Number(process.env.MAX_IN_FLIGHT ?? 24);
const node = liveOrigin ? null : new URL(nodeUrl);

const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm", ".css": "text/css", ".json": "application/json", ".svg": "image/svg+xml", ".png": "image/png" };

// The deploy's site: the bundle at the root, a config.json, /studio/api to the node.
function serve() {
  const server = createServer(async (req, res) => {
    const url = new URL(req.url, "http://x");
    if (url.pathname.startsWith("/studio/api/") || url.pathname === "/studio/api") {
      const upstream = httpRequest({ host: node.hostname, port: node.port, path: req.url.slice("/studio/api".length) || "/", method: req.method, headers: { ...req.headers, host: node.host } }, (answer) => {
        res.writeHead(answer.statusCode, answer.headers);
        answer.pipe(res);
      });
      upstream.on("error", () => res.writeHead(502).end());
      req.pipe(upstream);
      return;
    }
    const headers = { "cross-origin-opener-policy": "same-origin", "cross-origin-embedder-policy": "require-corp" };
    if (url.pathname === "/config.json") return res.writeHead(200, { ...headers, "content-type": "application/json" }).end(JSON.stringify({ drive: "/studio/api", callback: "/auth/callback" }));
    const path = normalize(decodeURIComponent(url.pathname)).replace(/^(\.\.[/\\])+/, "");
    let file = join(publicDir, path);
    if (!existsSync(file) || path.endsWith("/")) {
      if (["/assets/", "/stage/", "/engine/", "/signal/"].some((folder) => path.startsWith(folder))) return res.writeHead(404, headers).end();
      file = join(publicDir, "index.html");
    }
    try {
      res.writeHead(200, { ...headers, "content-type": types[extname(file)] ?? "application/octet-stream" }).end(await readFile(file));
    } catch {
      res.writeHead(404, headers).end();
    }
  });
  // The sync's WebSocket: bytes passed through.
  server.on("upgrade", (req, socket, head) => {
    const upstream = connect(Number(node.port), node.hostname, () => {
      const path = req.url.slice("/studio/api".length) || "/";
      upstream.write(`${req.method} ${path} HTTP/1.1\r\n` + Object.entries({ ...req.headers, host: node.host }).map(([k, v]) => `${k}: ${v}`).join("\r\n") + "\r\n\r\n");
      if (head.length) upstream.write(head);
      socket.pipe(upstream);
      upstream.pipe(socket);
    });
    upstream.on("error", () => socket.destroy());
    socket.on("error", () => upstream.destroy());
  });
  return new Promise((ok) => server.listen(0, "127.0.0.1", () => ok(server)));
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

async function browser() {
  const profile = await mkdtemp(join(tmpdir(), "open-large-chrome-"));
  const chrome = spawn(await chromePath(), ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--hide-scrollbars", "--enable-unsafe-swiftshader"], { stdio: ["ignore", "ignore", "pipe"] });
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
  const seen = { errors: [], requests: [], inFlight: 0, peak: 0, ids: new Map() };
  const listeners = [];
  socket.addEventListener("message", ({ data }) => {
    const message = JSON.parse(data);
    if (message.id && waiting.has(message.id)) {
      const { ok, fail } = waiting.get(message.id);
      waiting.delete(message.id);
      message.error ? fail(new Error(message.error.message)) : ok(message.result);
    } else if (message.method === "Runtime.exceptionThrown") {
      seen.errors.push("exception: " + (message.params.exceptionDetails.exception?.description ?? message.params.exceptionDetails.text).slice(0, 300));
    } else if (message.method === "Runtime.consoleAPICalled") {
      const said = message.params.args.map((a) => a.value ?? a.description).join(" ").slice(0, 400);
      if (message.params.type === "error" || /panick/.test(said)) seen.errors.push("console.error: " + said);
    } else if (message.method === "Network.requestWillBeSent") {
      const { url: requested } = message.params.request;
      seen.requests.push({ url: requested, at: Date.now() });
      seen.ids.set(message.params.requestId, requested);
      seen.inFlight += 1;
      seen.peak = Math.max(seen.peak, seen.inFlight);
    } else if (message.method === "Network.loadingFinished" || message.method === "Network.loadingFailed") {
      if (seen.ids.delete(message.params.requestId)) seen.inFlight -= 1;
    }
    for (const listener of listeners) listener(message);
  });
  const send = (method, params = {}, sessionId) => new Promise((ok, fail) => {
    const id = next++;
    waiting.set(id, { ok, fail });
    socket.send(JSON.stringify({ id, method, params, sessionId }));
  });
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  const page = (method, params) => send(method, params, sessionId);
  for (const domain of ["Page", "Runtime", "Network"]) await page(`${domain}.enable`);
  const close = async () => {
    // Not awaited: Chrome closes before it can answer.
    send("Browser.close").catch(() => {});
    socket.close();
    await new Promise((ok) => { if (chrome.exitCode !== null) ok(); else chrome.once("exit", ok); setTimeout(ok, 3000); });
    if (chrome.exitCode === null) chrome.kill("SIGKILL");
    await rm(profile, { recursive: true, force: true });
  };
  return { page, seen, close };
}

const results = [];
function check(name, passed, detail = "") {
  results.push(passed);
  console.log(`${passed ? "ok  " : "FAIL"} ${label}: ${name}${detail ? " — " + detail : ""}`);
}

await mkdir(shots, { recursive: true });
const server = liveOrigin ? null : await serve();
const origin = liveOrigin ?? `http://127.0.0.1:${server.address().port}`;
const { page, seen, close } = await browser();
const js = async (expression) => {
  const { result, exceptionDetails } = await page("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
  if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
  return result.value;
};
// A signed-in page, from a device's session: the token goes from its config file
// into the page's storage in this process, and is never printed.
async function signIn() {
  if (!process.env.SESSION_CONFIG) return false;
  const config = JSON.parse(await readFile(process.env.SESSION_CONFIG, "utf8"));
  if (!config.token || !config.issuer) throw new Error("the device isn't signed in (drive --dir D sign-in)");
  await page("Page.navigate", { url: `${origin}/` }); // the landing: same origin, the app not loaded
  await new Promise((ok) => setTimeout(ok, 1500));
  const tokens = JSON.stringify({ issuer: config.issuer, client_id: "drive", access_token: config.token, refresh_token: null, expires_at: Date.now() + 3600e3 });
  await js(`localStorage.setItem("drive:auth", ${JSON.stringify(tokens)}); true`);
  return true;
}
try {
  const signed = await signIn();
  for (const [shape, width, height] of [["desktop", 1440, 900], ["phone", 390, 844]]) {
    const tag = `${label} ${shape}`;
    seen.requests.length = 0; seen.errors.length = 0; seen.peak = 0; seen.inFlight = 0; seen.ids.clear();
    await page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: width < 600 });
    const t0 = Date.now();
    await page("Page.navigate", { url: `${origin}/home${signed ? "" : "?"}` });
    // Reached: the set's Overview (its Open button), or the page said why not.
    let state = "waiting";
    while (Date.now() - t0 < budget) {
      state = await js(`document.querySelector("[data-home-press=open-view]") ? "overview" : document.querySelector("[data-sign-in]") ? "signed out: the Sign in page" : document.querySelector("[data-opening-failed]") ? "failed: " + document.querySelector("[data-opening-failed]").textContent : document.querySelector("[data-opening]") ? "opening: " + document.querySelector("[data-opening]").innerText.replace(/\\s+/g, " ") : "other"`).catch(() => "loading");
      if (state === "overview" || state.startsWith("failed") || state.startsWith("signed out")) break;
      await new Promise((ok) => setTimeout(ok, 250));
    }
    const took = Date.now() - t0;
    const tree = seen.requests.filter((r) => /\/tree\?/.test(r.url)).length;
    const files = seen.requests.filter((r) => /\/tree\/file\?/.test(r.url)).length;
    console.log(`     ${tag}: state "${state.slice(0, 200)}" after ${took} ms; ${seen.requests.length} requests (${tree} /tree, ${files} /tree/file), up to ${seen.peak} in flight`);
    await new Promise((ok) => setTimeout(ok, 800));
    const png = await page("Page.captureScreenshot", { format: "png" });
    await writeFile(join(shots, `${label}-${shape}-open-large.png`), Buffer.from(png.data, "base64"));
    check(`${shape}: reaches the Overview within ${budget} ms`, state === "overview", `${state.slice(0, 200)} (${took} ms)`);
    check(`${shape}: lists the library in at most ${maxTree} /tree requests`, tree <= maxTree, `${tree}`);
    check(`${shape}: never more than ${maxInFlight} requests at once`, seen.peak <= maxInFlight, `${seen.peak}`);
    check(`${shape}: no console errors`, seen.errors.length === 0, seen.errors.slice(0, 3).join(" | "));
  }
} finally {
  await close();
  server?.close();
}
process.exit(results.every(Boolean) ? 0 : 1);
