// The three apps' web builds in headless Chrome (docs/apps.md, "Web"): each
// bundle served under its own base path, opened on the made-up library at a
// phone's and a desktop's width. Each lands on a set's Overview; Open goes
// into its view; every tab of the view shows its page; Back returns to the
// Overview. The console must stay free of errors. Screenshots of the
// Overview and each view's tabs go to the shots folder; the wasm each
// bundle ships is weighed (raw and brotli, as dx wrote it).
//
//   node tests/web/apps-check.mjs <dx folder: target/dx> [shots dir] [app…]
//
// Chrome: $CHROME, else Playwright's headless shell in ~/.cache.
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { readFile, mkdir, writeFile, readdir, mkdtemp, rm, stat } from "node:fs/promises";
import { existsSync } from "node:fs";
import { join, extname, normalize } from "node:path";
import { homedir, tmpdir } from "node:os";

const dx = process.argv[2];
const shots = process.argv[3] ?? join(tmpdir(), "apps-web-shots");
const only = process.argv.slice(4);
if (!dx) {
  console.error("usage: node tests/web/apps-check.mjs <target/dx> [shots dir] [session|ignition|signal …]");
  process.exit(2);
}

// Each app: its package, where it's served, its view's tabs as the pill
// labels them, and what each tab's page shows once it's there.
const APPS = [
  {
    name: "session", package: "session-web", base: "session",
    overview: ["Overview", "Teams", "Chart", "Lyrics"],
    view: ["Session", "Mixer", "FX", "Editor"],
    shows: (tab) => tab === "Mixer"
      ? `[...document.querySelectorAll("[data-session-view=Mixer] canvas")].some((c) => c.width > 0)`
      : `[...document.querySelectorAll("[data-session-view=Arrangement] canvas")].some((c) => c.width > 0)`,
  },
  {
    name: "ignition", package: "ignition-web", base: "ignition",
    overview: ["Overview"],
    view: ["Ignition", "Looks", "FX", "Rig"],
    // Its More: the lighting cue list, the rig's addresses, colour presets.
    more: true,
    shows: () => `!!document.getElementById("ignition-stage-frame")`,
  },
  {
    name: "signal", package: "signal-web-app", base: "signal",
    overview: ["Overview"],
    view: ["Signal", "Switches", "Macros", "Browser"],
    shows: (tab) => `(document.querySelector("[data-signal-tab=${tab}]")?.innerText.trim().length ?? 0) > 0`,
  },
].filter((app) => !only.length || only.includes(app.name));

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

// Every app's bundle under /<base>/, as the deploy would serve them side by
// side on one origin; any path that isn't a file is its app's page.
function serve(roots) {
  const server = createServer(async (req, res) => {
    const url = new URL(req.url, "http://x");
    const [, base] = url.pathname.split("/");
    const root = roots[base];
    if (!root) return res.writeHead(404).end();
    const path = normalize(decodeURIComponent(url.pathname).slice(base.length + 1)).replace(/^(\.\.[/\\])+/, "");
    let file = join(root, path);
    if (!existsSync(file) || path.endsWith("/")) {
      // A missing file under a folder of files (stage/, signal/) is missing,
      // not the page: the made-up library has no config.json.
      if (/\.[a-z0-9]+$/i.test(path)) return res.writeHead(404).end();
      file = join(root, path.startsWith("/stage/") ? "stage/index.html" : "index.html");
    }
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
  return new Promise((ok) => server.listen(0, "127.0.0.1", () => ok(server)));
}

async function browser() {
  const profile = await mkdtemp(join(tmpdir(), "apps-web-chrome-"));
  const chrome = spawn(await chromePath(), [
    "--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`,
    "--no-first-run", "--enable-unsafe-webgpu", "--use-angle=swiftshader",
    // WebGPU on SwiftShader's Vulkan, for Ignition's stage (docs/web.md).
    "--enable-features=Vulkan", "--use-vulkan=swiftshader", "--enable-unsafe-swiftshader", "--hide-scrollbars",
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
  // What the page (and the stage's frame) says: errors apart from warnings.
  const errors = [];
  const warnings = [];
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
      else if (message.params.type === "warning") warnings.push("console.warn: " + said);
    } else if (message.method === "Log.entryAdded" && message.params.entry.level === "error") {
      errors.push(`log (${message.params.entry.source}): ${message.params.entry.text} ${message.params.entry.url ?? ""}`.slice(0, 600));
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
  const close = async () => {
    try { await send("Browser.close"); } catch {}
    socket.close();
    await new Promise((ok) => { if (chrome.exitCode !== null) ok(); else chrome.once("exit", ok); setTimeout(ok, 3000); });
    if (chrome.exitCode === null) chrome.kill("SIGKILL");
    await rm(profile, { recursive: true, force: true });
  };
  return { page, errors, warnings, close };
}

const results = [];
function check(name, passed, detail = "") {
  results.push({ name, passed, detail });
  console.log(`${passed ? "ok  " : "FAIL"} ${name}${detail ? " — " + detail : ""}`);
}

const mb = (bytes) => `${(bytes / 1e6).toFixed(2)} MB`;

// The wasm a bundle ships: each file under assets/ (raw, and its .br beside
// it) and those in its folders of its own (stage/, signal/, engine/).
async function weigh(root) {
  const found = [];
  const walk = async (folder) => {
    for (const entry of await readdir(folder, { withFileTypes: true })) {
      const path = join(folder, entry.name);
      if (entry.isDirectory()) await walk(path);
      else if (entry.name.endsWith(".wasm")) {
        const raw = (await stat(path)).size;
        const br = existsSync(path + ".br") ? (await stat(path + ".br")).size : null;
        found.push({ file: path.slice(root.length + 1), raw, br });
      }
    }
  };
  await walk(root);
  return found;
}

async function run() {
  await mkdir(shots, { recursive: true });
  const roots = {};
  for (const app of APPS) {
    const root = join(dx, app.package, "release/web/public");
    if (!existsSync(join(root, "index.html"))) {
      check(`${app.name}: bundled`, false, `no ${root}/index.html (just web-app-${app.name})`);
      continue;
    }
    roots[app.base] = root;
    for (const { file, raw, br } of await weigh(root)) console.log(`     ${app.name}: ${file} ${mb(raw)}${br ? `, brotli ${mb(br)}` : ""}`);
  }
  const server = await serve(roots);
  const origin = `http://127.0.0.1:${server.address().port}`;
  const { page, errors, warnings, close } = await browser();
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
  const press = (selector) => js(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); if (!el) return false; el.click(); return true; })()`);
  const pill = () => js(`[...document.querySelectorAll("[data-home-pill] [data-home-tab]")].map((b) => b.dataset.homeTab).filter(Boolean)`);
  const on = () => js(`document.querySelector("[data-home-pill] [data-home-on=page]")?.dataset.homeTab ?? ""`);
  const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

  try {
    for (const app of APPS.filter((app) => roots[app.base])) {
      for (const [label, width, height] of [["phone", 390, 844], ["desktop", 1440, 900]]) {
        const tag = `${app.name} ${label}`;
        const before = errors.length;
        await page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: width < 600 });
        const t0 = Date.now();
        await page("Page.navigate", { url: `${origin}/${app.base}/?fixture` });
        await until(`document.querySelector("[data-studio-web]") || document.querySelector("[data-opening-failed]")`, 60000);
        const failed = await js(`document.querySelector("[data-opening-failed]")?.textContent ?? ""`);
        check(`${tag}: opens`, !failed && !!(await js(`!!document.querySelector("[data-studio-web]")`)), failed || `${Date.now() - t0} ms`);

        // Lands on the set's Overview: its songs, its own tabs, Open.
        const overview = await until(`document.body.innerText.includes("Sunday Morning") && !!document.querySelector("[data-home-press=open-view]") && document.body.innerText`, 20000);
        check(`${tag}: lands on the set's Overview with Open`, !!overview, overview ? overview.slice(0, 100).replace(/\s+/g, " ") : (await js(`document.body.innerText.slice(0, 160)`)).replace(/\s+/g, " "));
        const overviewTabs = await pill();
        check(`${tag}: the Overview's tabs are ${app.name}'s`, app.overview.every((tab) => overviewTabs.includes(tab)) && overviewTabs.every((tab) => [...app.overview, "More"].includes(tab)), overviewTabs.join(" · "));
        await wait(400);
        await shot(`${app.name}-${label}-overview`);

        // Open: into the app's view, one tab set, Back beside it.
        await press("[data-home-press=open-view]");
        const viewTabs = await until(`(() => { const t = [...document.querySelectorAll("[data-home-pill] [data-home-tab]")].map((b) => b.dataset.homeTab).filter(Boolean); return t.includes(${JSON.stringify(app.view[0])}) && t; })()`, 10000);
        check(`${tag}: Open goes into ${app.view.join(" · ")}`, same(viewTabs, app.more ? [...app.view, "More"] : app.view), viewTabs ? viewTabs.join(" · ") : (await pill()).join(" · "));
        check(`${tag}: Back is beside the pill`, (await js(`!!document.querySelector("[data-home-press=back]")`)) === true);

        for (const tab of app.view) {
          await js(`[...document.querySelectorAll("[data-home-pill] [data-home-tab]")].find((b) => b.dataset.homeTab === ${JSON.stringify(tab)})?.click()`);
          const here = await until(`(document.querySelector("[data-home-pill] [data-home-on=page]")?.dataset.homeTab === ${JSON.stringify(tab)}) && (${app.shows(tab)})`, 30000);
          check(`${tag}: ${tab} shows its page`, here === true, here ? "" : `on ${await on()}`);
          // The view's first tab at both widths; the rest at the desktop's.
          if (tab === app.view[0] || label === "desktop") {
            if (app.name === "ignition" && tab === app.view[0]) {
              // The stage's own page: drawn on WebGPU (SwiftShader here).
              const host = `document.getElementById("ignition-stage-frame")?.contentDocument?.getElementById("ignition-stage-host")`;
              const stage = await until(`(() => { const h = ${host}; const s = h?.dataset.stage; return (s === "drawn" || s?.startsWith("failed")) && { ...h.dataset }; })()`, 120000);
              check(`${tag}: the stage draws`, stage?.stage === "drawn", stage ? `${stage.stage}, ${stage.pictures} picture(s), fed ${stage.fed}, ${stage.lit} lit` : "no stage");
              await wait(1500);
            } else if (app.name === "session") {
              await wait(800);
            } else {
              await wait(400);
            }
            await shot(`${app.name}-${label}-${tab.toLowerCase()}`);
          }
        }

        if (app.name === "signal" && label === "desktop") {
          // Load, on the Signal page: the rig in this page's worklet (signal/ beside the page).
          await js(`[...document.querySelectorAll("[data-home-pill] [data-home-tab]")].find((b) => b.dataset.homeTab === "Signal")?.click()`);
          await until(`!!document.querySelector("[data-signal-load]")`, 10000);
          await press("[data-signal-load]");
          const loaded = await until(`document.querySelector("[data-signal-rig-row]")?.dataset.signalRigRow === "loaded" || document.querySelector("[data-signal-live=unavailable]")?.innerText`, 30000);
          check(`${tag}: Load starts the rig`, loaded === true, String(loaded ?? (await js(`document.querySelector("[data-signal-rig-row]")?.innerText ?? "no row"`))).replace(/\s+/g, " "));
          await press("[data-signal-unload]");
          check(`${tag}: Unload stops it`, (await until(`document.querySelector("[data-signal-rig-row]")?.dataset.signalRigRow === "controller"`, 5000)) === true);
        }

        await press("[data-home-press=back]");
        const back = await until(`(() => { const t = [...document.querySelectorAll("[data-home-pill] [data-home-tab]")].map((b) => b.dataset.homeTab); return t.includes("Overview") && !!document.querySelector("[data-home-press=open-view]"); })()`, 10000);
        check(`${tag}: Back returns to the Overview`, back === true);
        // Missing by design: config.json (none: the made-up library) and the
        // venue's areas.json (read as optional). Listed, not failed.
        const expected = (line) => /404/.test(line) && /\/config\.json|\/areas\.json/.test(line);
        const said = errors.slice(before).filter((line) => !expected(line));
        const known = errors.slice(before).filter(expected);
        if (known.length) console.log(`     ${tag}: expected 404s: ${known.map((line) => line.split(" ").pop()).join(", ")}`);
        check(`${tag}: no console errors`, said.length === 0, said.slice(0, 5).join(" | "));
      }
    }
  } finally {
    await close();
    server.close();
  }
  if (warnings.length) console.log(`     ${warnings.length} console warning(s), e.g.: ${[...new Set(warnings)].slice(0, 3).join(" | ")}`);
  const failed = results.filter((result) => !result.passed);
  console.log(`\n${results.length - failed.length}/${results.length} passed; screenshots in ${shots}`);
  process.exit(failed.length ? 1 : 0);
}

run().catch((why) => {
  console.error(why);
  process.exit(1);
});
