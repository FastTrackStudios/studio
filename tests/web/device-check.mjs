// An agent reaching a web app through the device relay (docs/mcp/devices.md),
// end to end on one machine: the relay (`device-relay`) started here with a
// made-up owner's token, Ignition's web build in headless Chrome on the
// made-up library, its owner's consent set (one tab `control` on
// 127.0.0.1, one `read` on localhost: separate storage), each tab dialling
// the relay; then `ignition mcp --relay` (with no Ignition on this machine)
// lists them (`studio_devices`), picks one (`studio_use_device`) and runs
// `lighting_setlist`, `transport_play`, `read_get_transport`,
// `transport_stop` on it; the read-only tab refuses a play; a closed tab
// goes offline and says so; the relay's audit log has a line a request.
//
//   node tests/web/device-check.mjs <ignition's web public dir> <ignition binary> <device-relay binary>
//
// Chrome: $CHROME, else Playwright's headless shell in ~/.cache.
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { readFile, mkdtemp, rm, writeFile, readdir } from "node:fs/promises";
import { existsSync } from "node:fs";
import { join, extname, normalize } from "node:path";
import { homedir, tmpdir } from "node:os";
import { createInterface } from "node:readline";

const [bundle, ignition, relayBin] = process.argv.slice(2);
if (!relayBin) {
  console.error("usage: node tests/web/device-check.mjs <ignition's web public dir> <ignition binary> <device-relay binary>");
  process.exit(2);
}

const results = [];
function check(name, passed, detail = "") {
  results.push({ name, passed });
  console.log(`${passed ? "ok  " : "FAIL"} ${name}${detail ? " — " + detail : ""}`);
}

async function chromePath() {
  if (process.env.CHROME) return process.env.CHROME;
  const cache = join(homedir(), ".cache/ms-playwright");
  for (const dir of (existsSync(cache) ? await readdir(cache) : []).sort().reverse()) {
    if (!dir.startsWith("chromium_headless_shell-")) continue;
    for (const sub of ["chrome-headless-shell-linux64/chrome-headless-shell", "chrome-linux/headless_shell"]) {
      const path = join(cache, dir, sub);
      if (existsSync(path)) return path;
    }
  }
  throw new Error("no headless Chrome: set CHROME");
}

const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm", ".css": "text/css", ".json": "application/json", ".svg": "image/svg+xml", ".png": "image/png", ".woff2": "font/woff2", ".ttf": "font/ttf" };

// The bundle at /ignition/, as the deploy serves it; no config.json: the made-up library.
function serve(root) {
  const server = createServer(async (req, res) => {
    const url = new URL(req.url, "http://x");
    if (!url.pathname.startsWith("/ignition")) return res.writeHead(404).end();
    const path = normalize(decodeURIComponent(url.pathname).slice("/ignition".length)).replace(/^(\.\.[/\\])+/, "");
    let file = join(root, path);
    if (!existsSync(file) || path.endsWith("/")) {
      if (/\.[a-z0-9]+$/i.test(path)) return res.writeHead(404).end();
      file = join(root, "index.html");
    }
    try {
      const body = await readFile(file);
      res.writeHead(200, { "content-type": types[extname(file)] ?? "application/octet-stream", "cross-origin-opener-policy": "same-origin", "cross-origin-embedder-policy": "require-corp" });
      res.end(body);
    } catch {
      res.writeHead(404).end();
    }
  });
  return new Promise((ok) => server.listen(0, "127.0.0.1", () => ok(server)));
}

async function browser() {
  const profile = await mkdtemp(join(tmpdir(), "device-check-chrome-"));
  const chrome = spawn(await chromePath(), ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--hide-scrollbars"], { stdio: ["ignore", "ignore", "pipe"] });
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
  const said = [];
  socket.addEventListener("message", ({ data }) => {
    const message = JSON.parse(data);
    if (message.id && waiting.has(message.id)) {
      const { ok, fail } = waiting.get(message.id);
      waiting.delete(message.id);
      message.error ? fail(new Error(message.error.message)) : ok(message.result);
    } else if (message.method === "Runtime.consoleAPICalled") {
      said.push(message.params.args.map((a) => a.value ?? a.description).join(" ").slice(0, 300));
    } else if (message.method === "Runtime.exceptionThrown") {
      said.push("exception: " + (message.params.exceptionDetails.exception?.description ?? message.params.exceptionDetails.text));
    }
  });
  const send = (method, params = {}, sessionId) => new Promise((ok, fail) => {
    const id = next++;
    waiting.set(id, { ok, fail });
    socket.send(JSON.stringify({ id, method, params, sessionId }));
  });
  // A tab whose owner set `access` (and the relay's token) before the page loads.
  const tab = async (url, access, token) => {
    const { targetId } = await send("Target.createTarget", { url: "about:blank" });
    const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
    const page = (method, params) => send(method, params, sessionId);
    await page("Page.enable");
    await page("Runtime.enable");
    await page("Page.addScriptToEvaluateOnNewDocument", { source: `localStorage.setItem("fts.device.access", ${JSON.stringify(access)}); localStorage.setItem("fts.device.token", ${JSON.stringify(token)});` });
    await page("Page.navigate", { url });
    return { targetId, page, close: () => send("Target.closeTarget", { targetId }) };
  };
  const close = async () => {
    try { await send("Browser.close"); } catch {}
    socket.close();
    await new Promise((ok) => { if (chrome.exitCode !== null) ok(); else chrome.once("exit", ok); setTimeout(ok, 3000); });
    if (chrome.exitCode === null) chrome.kill("SIGKILL");
    await rm(profile, { recursive: true, force: true });
  };
  return { tab, said, close };
}

// The relay, on a port of its own; answers its address.
async function relay(dir, token) {
  const tokens = join(dir, "tokens.txt");
  await writeFile(tokens, `owner ${token}\n`, { mode: 0o600 });
  const child = spawn(relayBin, ["--listen", "127.0.0.1:0", "--tokens", tokens, "--audit", join(dir, "audit.jsonl")], { stdio: ["ignore", "pipe", "inherit"], env: { ...process.env, OTEL_SDK_DISABLED: "true" } });
  const addr = await new Promise((ok, fail) => {
    const timer = setTimeout(() => fail(new Error("the relay didn't start")), 20000);
    createInterface({ input: child.stdout }).on("line", (line) => {
      const found = line.match(/listening on (\S+)/);
      if (found) { clearTimeout(timer); ok(found[1]); }
    });
  });
  return { child, url: `ws://${addr}` };
}

// `ignition mcp --relay` over stdio, with no Ignition on this machine (a runtime folder of its own).
async function mcp(dir, url, token) {
  const tokenFile = join(dir, "relay-token");
  await writeFile(tokenFile, token, { mode: 0o600 });
  const runtime = await mkdtemp(join(tmpdir(), "device-check-run-"));
  const child = spawn(ignition, ["mcp", "--relay", url, "--relay-token-file", tokenFile], { stdio: ["pipe", "pipe", "pipe"], env: { ...process.env, XDG_RUNTIME_DIR: runtime, OTEL_SDK_DISABLED: "true" } });
  let stderr = "";
  child.stderr.on("data", (chunk) => { stderr += chunk; });
  let next = 1;
  const waiting = new Map();
  createInterface({ input: child.stdout }).on("line", (line) => {
    const message = JSON.parse(line);
    if (message.id && waiting.has(message.id)) {
      waiting.get(message.id)(message);
      waiting.delete(message.id);
    }
  });
  const ask = (method, params) => new Promise((ok, fail) => {
    const id = next++;
    const timer = setTimeout(() => fail(new Error(`${method}: no answer (stderr: ${stderr.slice(-400)})`)), 90000);
    waiting.set(id, (message) => { clearTimeout(timer); ok(message); });
    child.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
  });
  await ask("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "device-check", version: "1" } });
  child.stdin.write(JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" }) + "\n");
  // A tool's answer: its JSON, and whether it's an error.
  const call = async (name, args = {}) => {
    const reply = await ask("tools/call", { name, arguments: args });
    const result = reply.result ?? {};
    const text = result.content?.find((part) => part.type === "text")?.text ?? JSON.stringify(reply.error ?? null);
    let json;
    try { json = JSON.parse(text); } catch { json = text; }
    return { error: !!result.isError || !!reply.error, json, text };
  };
  const tools = async () => (await ask("tools/list", {})).result.tools.map((tool) => tool.name);
  return { call, tools, stop: async () => { child.kill("SIGTERM"); await rm(runtime, { recursive: true, force: true }); }, stderr: () => stderr };
}

const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

async function run() {
  if (!existsSync(join(bundle, "index.html"))) throw new Error(`no ${bundle}/index.html: build ignition's web page first`);
  const dir = await mkdtemp(join(tmpdir(), "device-check-"));
  const token = `t-${Math.random().toString(36).slice(2)}${Math.random().toString(36).slice(2)}`;
  const relayed = await relay(dir, token);
  const server = await serve(bundle);
  const port = server.address().port;
  const chrome = await browser();
  const agent = await mcp(dir, relayed.url, token);
  try {
    const device = encodeURIComponent(relayed.url);
    const controlled = await chrome.tab(`http://127.0.0.1:${port}/ignition/?device=${device}`, "control", token);
    await chrome.tab(`http://localhost:${port}/ignition/?device=${device}`, "read", token);
    const names = await agent.tools();
    check("ignition mcp starts with no Ignition on this machine and offers the device tools", names.includes("studio_devices") && names.includes("studio_use_device"), `${names.length} tools`);

    // Both tabs registered (the wasm loads, the set opens, the page dials out).
    let listed = { devices: [] };
    const until = Date.now() + 120000;
    while (Date.now() < until) {
      listed = (await agent.call("studio_devices")).json;
      if ((listed.devices ?? []).filter((d) => d.platform === "web" && d.online && d.open?.setlist).length >= 2) break;
      await sleep(500);
    }
    const web = (listed.devices ?? []).filter((d) => d.platform === "web" && d.online);
    check("studio_devices lists both tabs, online, with what each shows", web.length === 2 && web.every((d) => d.open?.setlist), JSON.stringify(web.map((d) => ({ device: d.device, name: d.name, access: d.access, open: d.open }))));
    if (web.length < 2) { console.log(chrome.said.filter((line) => /device|panic|exception/i.test(line)).slice(-10).join("\n")); return; }
    const control = web.find((d) => d.access === "control");
    const read = web.find((d) => d.access === "read");

    const before = await agent.call("transport_play");
    check("before a device is chosen, a call says to choose one", before.error && /studio.use_device/.test(before.text), before.text.slice(0, 160));

    const chosen = await agent.call("studio_use_device", { device: control.device });
    check("studio_use_device picks the controlled tab", !chosen.error && chosen.json.device === control.device, chosen.text.slice(0, 160));

    const lights = await agent.call("lighting_setlist");
    check("lighting_setlist runs on the tab: the open set's songs with their lights", !lights.error && lights.json.songs?.length > 0, `${lights.json.name}: ${lights.json.songs?.length} songs, ${lights.json.lit} lit`);

    const played = await agent.call("transport_play");
    const playing = await agent.call("read_get_transport");
    check("transport_play plays the set in the tab", !played.error && playing.json.playing === true && !!playing.json.song?.title, playing.text.slice(0, 200));
    await sleep(600);
    const later = await agent.call("read_get_transport");
    check("the tab's playhead moves on", later.json.seconds > playing.json.seconds, `${playing.json.seconds?.toFixed(2)} s → ${later.json.seconds?.toFixed(2)} s`);

    // Round trips: agent → relay → tab → back.
    const times = [];
    for (let n = 0; n < 20; n++) {
      const started = performance.now();
      await agent.call("read_get_transport");
      times.push(performance.now() - started);
    }
    times.sort((a, b) => a - b);
    check("a read's round trip through the relay and the tab", true, `median ${times[10].toFixed(1)} ms, worst ${times[19].toFixed(1)} ms (20 reads, one machine)`);

    const stopped = await agent.call("transport_stop");
    const after = await agent.call("read_get_transport");
    check("transport_stop stops it", !stopped.error && after.json.playing === false, after.text.slice(0, 160));

    const unserved = await agent.call("history_undo");
    check("what a tab doesn't serve, it says", unserved.error && /doesn't serve|not_served|web tab/.test(unserved.text), unserved.text.slice(0, 160));

    await agent.call("studio_use_device", { device: read.device });
    const refused = await agent.call("transport_play");
    const readable = await agent.call("lighting_setlist");
    check("the read-only tab refuses a play and answers a read", refused.error && /read only|not_allowed/.test(refused.text) && !readable.error, refused.text.slice(0, 160));

    await agent.call("studio_use_device", { device: control.device });
    await controlled.close();
    let gone = null;
    const offlineBy = Date.now() + 15000;
    while (Date.now() < offlineBy) {
      gone = (await agent.call("studio_devices")).json.devices.find((d) => d.device === control.device);
      if (gone && !gone.online) break;
      await sleep(300);
    }
    const unreachable = await agent.call("read_get_transport");
    check("a closed tab is listed offline and its calls say so", gone && !gone.online && unreachable.error && /offline/.test(unreachable.text), unreachable.text.slice(0, 160));

    const audit = (await readFile(join(dir, "audit.jsonl"), "utf8")).trim().split("\n").map((line) => JSON.parse(line));
    check("the relay's audit log has a line a request, with no arguments", audit.length >= 25 && audit.every((line) => line.user === "owner" && !("args" in line)), `${audit.length} lines; e.g. ${JSON.stringify(audit.find((line) => line.what === "transport.play"))}`);
  } finally {
    await agent.stop();
    await chrome.close();
    server.close();
    relayed.child.kill("SIGTERM");
    await rm(dir, { recursive: true, force: true });
  }
}

try {
  await run();
} catch (why) {
  check("ran", false, why.stack ?? String(why));
}
const failed = results.filter((result) => !result.passed);
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
