// A first-run walk of one of the web apps (docs/onboarding/README.md): a fresh
// Chrome profile (no account, nothing remembered), the steps of one journey
// from a JSON file, and for each step what the screen offers (its headings,
// buttons and links) and a small JPEG shot. It is how the "today" column of
// each journey's page was recorded; it asserts nothing.
//
//   node tests/web/onboarding-walk.mjs <steps.json> <shots dir> [width]
//
// steps.json: [{"goto": url} | {"click": text} | {"type": [selector, text]}
//              | {"wait": ms} | {"shot": name} | {"note": text}]
// A click finds the smallest visible element whose text or aria-label is
// exactly `text` (else starts with it), and presses it.
import { spawn } from "node:child_process";
import { mkdir, writeFile, readFile, readdir, mkdtemp, rm } from "node:fs/promises";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { homedir, tmpdir } from "node:os";

const [stepsFile, shots = join(tmpdir(), "onboarding-shots"), width = "1280"] = process.argv.slice(2);
if (!stepsFile) {
  console.error("usage: node tests/web/onboarding-walk.mjs <steps.json> <shots dir> [width]");
  process.exit(2);
}
const steps = JSON.parse(await readFile(stepsFile, "utf8"));
const phone = Number(width) < 600;

async function chromePath() {
  if (process.env.CHROME) return process.env.CHROME;
  const cache = join(homedir(), ".cache/ms-playwright");
  for (const dir of (await readdir(cache)).sort().reverse()) {
    const path = join(cache, dir, "chrome-headless-shell-linux64/chrome-headless-shell");
    if (existsSync(path)) return path;
  }
  throw new Error("no headless Chrome: set CHROME");
}

const profile = await mkdtemp(join(tmpdir(), "onboarding-chrome-"));
const chrome = spawn(await chromePath(), [
  "--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run",
  "--enable-unsafe-webgpu", "--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--hide-scrollbars",
  "--use-fake-ui-for-media-stream", "--use-fake-device-for-media-stream", "--autoplay-policy=no-user-gesture-required",
], { stdio: ["ignore", "ignore", "pipe"] });
const ws = await new Promise((ok, fail) => {
  let text = "";
  const timer = setTimeout(() => fail(new Error("Chrome didn't start")), 20000);
  chrome.stderr.on("data", (chunk) => {
    text += chunk;
    const found = text.match(/DevTools listening on (ws:\/\/\S+)/);
    if (found) { clearTimeout(timer); ok(found[1]); }
  });
});
const socket = new WebSocket(ws);
await new Promise((ok) => socket.addEventListener("open", ok, { once: true }));
let next = 1;
const waiting = new Map();
const errors = [];
socket.addEventListener("message", ({ data }) => {
  const m = JSON.parse(data);
  if (m.id && waiting.has(m.id)) {
    const { ok, fail } = waiting.get(m.id);
    waiting.delete(m.id);
    m.error ? fail(new Error(m.error.message)) : ok(m.result);
  } else if (m.method === "Runtime.exceptionThrown") {
    errors.push(m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text);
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
await page("Emulation.setDeviceMetricsOverride", {
  width: Number(width), height: phone ? 844 : 800, deviceScaleFactor: 1, mobile: phone,
});
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
const evaluate = async (expression) =>
  (await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result.value;

// What the screen offers a newcomer: headings, then every visible control.
const offers = `(() => {
  const seen = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== "hidden"; };
  const label = (e) => (e.getAttribute("aria-label") || e.innerText || e.value || e.title || "").trim().replace(/\\s+/g, " ").slice(0, 60);
  const heads = [...document.querySelectorAll("h1,h2,h3,[role=heading]")].filter(seen).map(label).filter(Boolean);
  const controls = [...document.querySelectorAll("button,a,[role=button],[role=tab],input,select")].filter(seen).map(label).filter(Boolean);
  return { url: location.href, title: document.title, heads: [...new Set(heads)].slice(0, 15), controls: [...new Set(controls)].slice(0, 60),
           text: (document.body?.innerText || "").replace(/\\s+/g, " ").slice(0, 400) };
})()`;

const clickBy = (text) => `(() => {
  const want = ${JSON.stringify(text)};
  const seen = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
  const label = (e) => (e.getAttribute("aria-label") || e.innerText || e.value || "").trim().replace(/\\s+/g, " ");
  const all = [...document.querySelectorAll("button,a,[role=button],[role=tab],[role=menuitem],li,div,span")].filter(seen);
  const exact = all.filter((e) => label(e) === want);
  const start = all.filter((e) => label(e).startsWith(want));
  const pick = (list) => list.sort((a, b) => label(a).length - label(b).length || a.innerHTML.length - b.innerHTML.length)[0];
  const e = pick(exact) || pick(start);
  if (!e) return false;
  e.scrollIntoView({ block: "center" });
  e.click();
  return label(e).slice(0, 60);
})()`;

await mkdir(shots, { recursive: true });
const log = [];
let n = 0;
for (const step of steps) {
  const entry = { step };
  try {
    if (step.goto) { await page("Page.navigate", { url: step.goto }); await sleep(step.settle ?? 6000); }
    if (step.click) { entry.clicked = await evaluate(clickBy(step.click)); await sleep(step.settle ?? 2500); }
    if (step.type) {
      const [selector, text] = step.type;
      entry.typed = await evaluate(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) return false; e.focus(); return true; })()`);
      if (entry.typed) await page("Input.insertText", { text });
      await sleep(step.settle ?? 1500);
    }
    if (step.wait) await sleep(step.wait);
    entry.offers = await evaluate(offers);
    if (step.shot) {
      n += 1;
      const { data } = await page("Page.captureScreenshot", { format: "jpeg", quality: 45 });
      const name = `${step.shot}${phone ? "-phone" : ""}.jpg`;
      await writeFile(join(shots, name), Buffer.from(data, "base64"));
      entry.shot = name;
    }
  } catch (error) {
    entry.error = String(error);
  }
  log.push(entry);
  console.log(JSON.stringify(entry));
}
console.log(JSON.stringify({ steps: steps.length, shots: n, errors: errors.slice(0, 10) }));
try { await send("Browser.close"); } catch {}
socket.close();
await sleep(500);
if (chrome.exitCode === null) chrome.kill("SIGKILL");
await rm(profile, { recursive: true, force: true });
