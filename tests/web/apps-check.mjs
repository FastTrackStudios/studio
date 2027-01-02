// The three apps' web builds in headless Chrome (docs/apps.md, "Web"): each
// bundle served at the root of an origin of its own (as the deploy's subdomains
// are: the app is at `/home`; `/`, its landing page, is tests/web/landing-check.mjs's), opened on the made-up library at a
// phone's and a desktop's width, plus Session on a tablet. Each lands on a
// set's Overview. Open enters its view, each tab shows its page and Back
// returns to the Overview. Ignition is its view alone (docs/apps.md, "No launchers"): its own
// window on the busk page, the set loaded from its Home, with no Overview,
// Open, Back or places. Signal opens straight into the rig
// (its `/home` names no set: no library, no sign-in): the rig's screen, Load
// and Unload, its views; a set's address still opens the set's Overview.
// The console must stay free of errors. Screenshots of the
// Overview and each view's tabs go to the shots folder; the wasm each
// bundle ships is weighed (raw and brotli, as dx wrote it).
//
//   node tests/web/apps-check.mjs <dx folder: target/dx> [shots dir] [app…]
//   APPS_LIVE='https://{app}.fasttrackstudio.app' node tests/web/apps-check.mjs - [shots dir] [app…]
//
// With APPS_LIVE the apps are the deployed sites, not local bundles: the same
// walk through the made-up library (`?fixture`), plus what only a deploy has:
// the landing page at `/` and `/index.html`, the app at `/home` and every other path
// that isn't a file (`/setlists/<id>`, `/auth/callback`), no redirect, real 404s
// for files that aren't there (`/assets`, `/stage`, `/engine`, `/signal`,
// `/_site`), the headers (COOP/COEP, `.wasm`), config.json, and Sign in going
// to the issuer with this app's own `/auth/callback` and the issuer's answer
// coming back to the same app (the issuer's registration of that callback is
// read from its config, not seen signed out).
//
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { readFile, mkdir, writeFile, readdir, mkdtemp, rm, stat } from "node:fs/promises";
import { existsSync } from "node:fs";
import { join, extname, normalize } from "node:path";
import { homedir, tmpdir } from "node:os";

const dx = process.argv[2];
const live = process.env.APPS_LIVE ?? "";
const shots = process.argv[3] ?? join(tmpdir(), "apps-web-shots");
const only = process.argv.slice(4);
if (!dx && !live) {
  console.error("usage: node tests/web/apps-check.mjs <target/dx> [shots dir] [session|ignition|signal …]");
  process.exit(2);
}

// Each app: its package, where it's served, its view's tabs as the pill
// labels them, and what each tab's page shows once it's there.
const APPS = [
  {
    name: "session", package: "session",
    // Its top-level navigation (docs/apps.md): Home, Setlists and its own place;
    // `foreign` is a link to another app's place.
    places: ["Home", "Setlists", "Sessions"], own: "Sessions", foreign: "/signal",
    overview: ["Overview", "Teams", "Chart", "Lyrics"],
    view: ["Session", "Mixer", "Editor"],
    // On a phone and a tablet the same set is a thumb's pages (session-touch).
    touch: ["Listen", "TCP", "Arrange", "Inspector", "Mix", "FX"],
    // Session's is the arrangement over the mixer, the Editor's the arrangement alone.
    shows: (tab) => `[...document.querySelectorAll("[data-session-view=${{ Session: "Session", Mixer: "Mixer" }[tab] ?? "Arrangement"}] canvas")].some((c) => c.width > 0)`,
  },
  {
    name: "ignition", package: "ignition",
    places: [], own: null, foreign: "/signal",
    // Its view alone: no Overview, Open, Back or places in front of it.
    alone: true,
    // Its own window's pages (ignition-pages), by their marks.
    view: ["Busk", "Show", "Looks", "FX", "Rig"],
    shows: (tab) => `document.querySelector("[data-page-shown]")?.dataset.pageShown === ${JSON.stringify(tab.toLowerCase())}`,
  },
  {
    name: "signal", package: "signal",
    places: ["Home", "Setlists", "Rig"], own: "Rig", foreign: "/sessions",
    // Its home is the rig, at once: no library, no sign-in (apps/studio-web,
    // `Opening::wants_rig_first`); its setlists open over it. A set's address is the Launcher's, and
    // asks a signed-out visitor to sign in.
    rigFirst: true,
    signIn: "/setlists/Sunday%20Morning",
    // The rig's views, by their foot buttons, and what each shows.
    rig: [["routing", "[data-signal-rig-first] canvas"], ["browser", "[data-browser]"], ["build", "[data-build]"]],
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

// One app's bundle at the root of an origin of its own, as the deploy serves
// each on its subdomain: a file is that file; a file that isn't there under a
// folder of files (assets/, stage/, engine/, signal/, _site/) is a 404; any
// other path, `/` too, is the app's page (it routes itself).
const filesOnly = ["/assets/", "/stage/", "/engine/", "/signal/", "/_site/"];
function serve(root, signedOut = false) {
  const server = createServer(async (req, res) => {
    const url = new URL(req.url, "http://x");
    const headers = { "cross-origin-opener-policy": "same-origin", "cross-origin-embedder-policy": "require-corp" };
    const path = normalize(decodeURIComponent(url.pathname)).replace(/^(\.\.[/\\])+/, "");
    // Match the signed-out Drive response used by check.mjs. Keep this
    // on its own origin so the fixture walks still have no config.json.
    if (signedOut) {
      const json = (value) => res.writeHead(200, { ...headers, "content-type": "application/json" }).end(JSON.stringify(value));
      if (path === "/config.json") return json({ drive: "/studio/api" });
      if (path === "/studio/api/orgs") return json({ signed_in: false, auth: { issuer: "https://auth.example", client_id: "drive" }, orgs: [], default: "" });
    }
    if (path === "/config.json") return res.writeHead(404, headers).end();
    let file = join(root, path);
    if (!existsSync(file) || path.endsWith("/")) {
      if (path.startsWith("/stage/") && path.endsWith("/")) file = join(root, "stage/index.html");
      else if (filesOnly.some((folder) => path.startsWith(folder))) return res.writeHead(404, headers).end();
      else file = join(root, "index.html");
    }
    try {
      const body = await readFile(file);
      res.writeHead(200, { ...headers, "content-type": types[extname(file)] ?? "application/octet-stream" });
      res.end(body);
    } catch {
      res.writeHead(404, headers).end();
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
  // Every address asked for, in order (`APPS_REQUESTS=<file>` keeps them).
  const requests = [];
  socket.addEventListener("message", ({ data }) => {
    const message = JSON.parse(data);
    if (message.id && waiting.has(message.id)) {
      const { ok, fail } = waiting.get(message.id);
      waiting.delete(message.id);
      message.error ? fail(new Error(message.error.message)) : ok(message.result);
    } else if (message.method === "Runtime.exceptionThrown") {
      errors.push("exception: " + (message.params.exceptionDetails.exception?.description ?? message.params.exceptionDetails.text));
    } else if (message.method === "Network.requestWillBeSent") {
      requests.push(message.params.request.url);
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
  await page("Network.enable");
  const close = async () => {
    // Chrome may be gone before it answers.
    await Promise.race([send("Browser.close").catch(() => {}), new Promise((ok) => setTimeout(ok, 3000))]);
    socket.close();
    await new Promise((ok) => { if (chrome.exitCode !== null) ok(); else chrome.once("exit", ok); setTimeout(ok, 3000); });
    if (chrome.exitCode === null) chrome.kill("SIGKILL");
    await rm(profile, { recursive: true, force: true });
  };
  return { page, errors, warnings, requests, close };
}

// One of the factory's captures: an amp's or a pedal's model, a cabinet's
// sound. They come with the desktop app; no bundle has one and no page asks.
const isCapture = (path) => /\/captures\/|\.nam(\.|\?|$)/i.test(path);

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
  // Each app's origin: a local server on its bundle, or its live site.
  const origins = {};
  const servers = [];
  for (const app of APPS) {
    if (live) {
      origins[app.name] = live.replace("{app}", app.name).replace(/\/$/, "");
      continue;
    }
    const root = join(dx, app.package, "release/web/public");
    if (!existsSync(join(root, "index.html"))) {
      check(`${app.name}: bundled`, false, `no ${root}/index.html (just web-app-${app.name})`);
      continue;
    }
    const captures = (await readdir(root, { recursive: true })).filter((path) => isCapture("/" + path));
    check(`${app.name}: no captures in its bundle`, captures.length === 0, captures.slice(0, 3).join(" "));
    for (const { file, raw, br } of await weigh(root)) console.log(`     ${app.name}: ${file} ${mb(raw)}${br ? `, brotli ${mb(br)}` : ""}`);
    const server = await serve(root);
    servers.push(server);
    origins[app.name] = `http://127.0.0.1:${server.address().port}`;
  }
  const { page, errors, warnings, requests, close } = await browser();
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

  // The browser's Back goes back a page, a reload stays on it, and Back still
  // works after one. `shows(tab)`: `tab` is the page showing; the view's tabs
  // have just been pressed in order.
  const historyWalk = async (app, tag, shows, views = app.view) => {
    const [first, second] = views.slice(-3);
    const here = (tab) => until(`(${shows(tab)}) && location.pathname`, 30000);
    await js(`history.back()`);
    const back = await here(second);
    check(`${tag}: the browser's Back goes from ${views.at(-1)} to ${second}`, !!back, back ?? (await js(`location.href`)));
    await page("Page.reload", {});
    await wait(500);
    const again = await here(second);
    check(`${tag}: a reload stays on ${second}`, !!again, again ?? (await js(`location.href`)));
    await js(`history.back()`);
    const further = await here(first);
    check(`${tag}: Back after a reload goes on to ${first}`, !!further, further ?? (await js(`location.href`)));
  };

  // A small fixture can fit a desktop. Narrow the bank for this gesture
  // without changing the device or switching to the phone layout.
  const mixerBank = async (tag, phone) => {
    // The bank's width, and so whether it needs an overview, comes with a
    // frame: what follows is timed from when the page has drawn one.
    const opened = Date.now();
    const drawn = await Promise.race([
      js(`new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(() => ok(true))))`),
      wait(30000),
    ]);
    check(`${tag}: the mixer is drawn`, drawn === true, `${Date.now() - opened} ms`);
    const toggle = "[data-mixer-master]";
    const master = phone ? "[data-touch-master]" : "[data-master]";
    const band = 'document.querySelector("[data-mixer-overview]")';
    const button = 'document.querySelector("[data-mixer-master]")';
    const pinned = `document.querySelector("${master}")`;
    const room = 'document.querySelector("[data-mixer]").getBoundingClientRect().width';
    const before = await js(room);
    const startsOpen = await js(`!!${band}`);
    const rack = `JSON.stringify([...document.querySelectorAll("[data-fx-add]")].map(e => [e.dataset.fxAdd, e.getBoundingClientRect().x]))`;
    const originalRack = await js(rack);
    await press(toggle);
    check(`${tag}: hiding Master gives its space to the bank`, await until(`!${pinned} && ${room} > ${before}`, 3000));
    check(`${tag}: hiding Master is remembered in this browser`, await js('localStorage.getItem("fts.mixer.master") === "false"'));
    await press(toggle);
    check(`${tag}: Master comes back`, await until(`!!${pinned} && ${room} === ${before}`, 3000));
    const bank = `${button}.parentElement`;
    const style = await js(`${bank}.style.cssText`);
    try {
      if (!startsOpen) {
        await js(`${bank}.style.maxWidth = "${phone ? 260 : 380}px"`);
      }
      const box = await until(`(() => {const r = ${band}?.getBoundingClientRect(); return r?.width && [r.x, r.y, r.width, r.height]})()`, 3000);
      check(`${tag}: the mixer overview has room for a press`, box && box[3] >= (phone ? 44 : 30));
      if (!box) return;
      if (phone) {
        // A compositor can move the bank before the app receives scroll.
        // Read the exposed edge in the same task, before any event handler.
        const covered = await js(`(() => {
          const canvas = document.querySelector("[data-bank-camera] canvas");
          const scroller = canvas.parentElement.parentElement;
          const start = scroller.scrollLeft;
          try {
            scroller.scrollLeft += 112;
            const view = scroller.getBoundingClientRect();
            const paint = canvas.getBoundingClientRect();
            return scroller.scrollLeft > start && paint.left <= view.left + 1 && paint.right >= view.right - 1;
          } finally {
            scroller.scrollLeft = start;
          }
        })()`);
        check(`${tag}: a fling leaves the advancing bank edge painted before scroll delivery`, covered);
      }
      const point = (type, fraction) => page("Input.dispatchMouseEvent", {
        type, x: box[0] + box[2] * fraction, y: box[1] + box[3] / 2,
        button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1,
      });
      await point("mousePressed", 0.01);
      await point("mouseMoved", 0.8);
      check(`${tag}: dragging the bank scrolls and names the middle strip`,
        await until(`Number(${band}?.dataset.scroll) > 0 && !!document.querySelector("[data-bank-name]")?.textContent`, 3000));
      await point("mouseReleased", 0.8);
      await point("mousePressed", 0.001);
      await point("mouseReleased", 0.001);
      check(`${tag}: pressing outside returns to the first strip`,
        await until(`Number(${band}?.dataset.scroll) === 0 && !document.querySelector("[data-bank-name]")`, 3000));
    } finally {
      await js(`${bank}.style.cssText = ${JSON.stringify(style)}`);
      // Layout can restore the outer width before the virtualized rack
      // has put back its controls. Wait for both before opening an effect.
      check(`${tag}: the mixer restores the original bank`, await until(
        `${room} === ${before} && !!${band} === ${startsOpen} && ${rack} === ${JSON.stringify(originalRack)}`, 5000));
    }
  };

  // The desktop's mixer in a browser: the song's name over it, the master's
  // strip, and an effect put on a track, which opens beside the mixer.
  const effectWalk = async (app, tag) => {
    check(`${tag}: the song's name stands over its pages`, !!(await js(`document.querySelector("[data-strip-title]")?.innerText`)));
    check(`${tag}: the mixer has the master's strip`, await js(`!!document.querySelector("[data-master] canvas")`));
    await mixerBank(tag, false);
    // The last strip there's room for: what opens takes its place.
    const strip = await js(`(() => {
      const room = document.querySelector("[data-master]").getBoundingClientRect().left + 1;
      const add = [...document.querySelectorAll("[data-fx-add^=Track]")].filter((e) => e.getBoundingClientRect().right <= room).at(-1);
      add.click();
      return add.dataset.fxAdd;
    })()`);
    const row = await until(`(() => { const e = [...document.querySelectorAll("*")].find((e) => !e.children.length && e.textContent.trim() === "Compressor"); const r = e?.getBoundingClientRect(); return r?.width && [r.x + r.width / 2, r.y + r.height / 2]; })()`, 5000);
    if (row) for (const type of ["mousePressed", "mouseReleased"]) await page("Input.dispatchMouseEvent", { type, x: row[0], y: row[1], button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
    const shown = `document.querySelector("[data-effect-window]")`;
    check(`${tag}: an effect put on a track opens`, (await until(`${shown}?.innerText.includes("Threshold")`, 8000)) === true, row ? "" : "no list of effects");
    const edges = await js(`[document.querySelector("[data-session-view]")?.getBoundingClientRect().right, ${shown}?.getBoundingClientRect().left]`);
    check(`${tag}: beside the mixer, not over it`, edges[0] <= edges[1], edges.join(" "));
    const [left, right, room] = (await until(`(() => {
      const at = document.querySelector(${JSON.stringify(`[data-fx-add="${strip}"]`)})?.getBoundingClientRect();
      const room = document.querySelector("[data-master]").getBoundingClientRect().left + 1;
      return at && at.left >= 0 && at.right <= room && [at.left, at.right, room];
    })()`, 3000)) || [];
    check(`${tag}: its strip still in view`, right <= room, `${strip} ${left} ${right} of ${room}`);
    await wait(400);
    await shot(`${app.name}-desktop-effect`);
    await press("[data-effect-window] [data-touch=shut]");
    check(`${tag}: and is put away`, (await until(`!${shown}`, 3000)) === true);
  };

  // The effect just put on, taken back and made again: by key, and on the line
  // under the mixer. Where one types, the keys are the field's.
  const undoWalk = async (tag) => {
    const slots = `document.querySelectorAll("[data-fx-slot]").length`;
    const key = async (name, modifiers) => {
      for (const type of ["rawKeyDown", "keyUp"]) await page("Input.dispatchKeyEvent", { type, key: name, code: "KeyZ", windowsVirtualKeyCode: 90, modifiers });
    };
    const [ctrl, cmd, shift] = [2, 4, 8];
    const at = await js(slots);
    const is = async (words, count) => check(`${tag}: ${words}`, (await until(`${slots} === ${count}`, 3000)) === true, `${at} -> ${await js(slots)}`);
    const bright = (id) => js(`getComputedStyle(document.querySelector("[data-testid=${id}]")).opacity === "1"`);
    check(`${tag}: Undo is bright, Redo isn't`, (await bright("undo")) && !(await bright("redo")));
    await key("z", ctrl);
    await is("Ctrl+Z takes the effect back", at - 1);
    check(`${tag}: then Redo is bright`, (await bright("redo")) === true);
    await key("Z", ctrl | shift);
    await is("Shift+Ctrl+Z has it again", at);
    await key("z", cmd);
    await is("Cmd+Z too", at - 1);
    await press("[data-testid=redo]");
    await is("Redo is on the line under the mixer", at);
    await js(`(() => { const field = document.createElement("input"); field.id = "typed"; document.body.append(field); field.focus(); })()`);
    await key("z", ctrl);
    await wait(300);
    await is("while one types, Ctrl+Z is the field's", at);
    await js(`document.querySelector("#typed").remove()`);
    await press("[data-testid=undo]");
    await is("Undo is there too", at - 1);
    await press("[data-testid=redo]");
    await until(`${slots} === ${at}`, 3000);
  };

  // The song's mastering section beside the mixer (desktop) or from More (a
  // thumb's): a limiter put in it, and the song heard with it at one press.
  const masteringWalk = async (app, tag, label, open) => {
    const section = `document.querySelector("[data-touch-mastering]")?.dataset.touchMastering`;
    // Which device the song sounds on: this page only controls at first.
    const mode = async (name) => {
      if (label !== "desktop") await press("[data-touch=line]");
      const button = `[data-mode-switch] [data-mode=${name}]`;
      await until(`!!document.querySelector("${button}")`, 3000);
      await press(button);
      check(`${tag}: ${name} is chosen`, (await until(`document.querySelector("[data-mode-switch]")?.dataset.modeSwitch === "${name}"`, 5000)) === true);
      if (label !== "desktop") await press("[data-touch=sheet-away]");
    };
    await open();
    check(`${tag}: the mastering section opens, and says where it's heard`, (await until(`${section} === "elsewhere"`, 5000)) === true, String(await js(section)));
    await press('[data-touch-to="Limiter"]');
    check(`${tag}: a limiter is put in it`, (await until(`!!document.querySelector("[data-touch-mastered-by]")`, 5000)) === true);
    await press("[data-touch=shut], [data-touch=sheet-close]");
    await mode("synced");
    await open();
    check(`${tag}: a song that plays here starts as its mix`, (await until(`${section} === "false"`, 5000)) === true, String(await js(section)));
    const hear = `[...document.querySelectorAll("[data-touch-switch]")].find((e) => e.dataset.touchSwitch.replace(/\\s/g, " ") === "Hear mastering")`;
    await js(`${hear}?.click()`);
    // Nothing has sounded: it's said to wait, not to be on.
    check(`${tag}: the section is waited for until the song sounds`, (await until(`${section} === "waits"`, 5000)) === true, String(await js(section)));
    // How much it changes the loudness is measured by the engine as it plays.
    // Pressed as by a person: a browser opens no sound otherwise.
    const play = label === "desktop" ? "[data-title-button=play]" : "[data-touch=play]";
    const playing = label === "desktop" ? `document.querySelector("[data-title-transport]")?.dataset.titleTransport === "playing"` : `document.querySelector("${play}")?.getAttribute("aria-label") === "Pause"`;
    if (!(await js(playing))) await page("Runtime.evaluate", { expression: `document.querySelector("${play}")?.click()`, userGesture: true });
    check(`${tag}: it plays`, (await until(playing, 5000)) === true);
    const words = `document.querySelector("[data-touch-mastering] small")?.innerText`;
    // The made-up song sounds for its first four seconds only: played again
    // from its start until the engine has caught some of it.
    const back = label === "desktop" ? "[data-title-button=back]" : "[data-touch=back]";
    for (let times = 0; times < 6 && !(await until(`/ dB |As loud as/.test(${words})`, 5000)); times++) {
      for (let sections = 0; sections < 4; sections++) await press(back);
    }
    check(`${tag}: its loudness is measured as it plays`, (await js(`/ dB |As loud as/.test(${words})`)) === true, `${await js(words)}, engine ${await js(`document.documentElement.dataset.engine`)}`);
    check(`${tag}: and only then is the switch on`, (await js(section)) === "true", String(await js(section)));
    await shot(`${app.name}-${label}-mastering`);
    await js(`${hear}?.click()`);
    check(`${tag}: and without it again`, (await until(`${section} === "false"`, 5000)) === true);
    if (await js(playing)) await press(label === "desktop" ? "[data-title-button=stop]" : play);
    await press("[data-touch=shut], [data-touch=sheet-close]");
    check(`${tag}: and is put away`, (await until(`!document.querySelector("[data-touch-mastering]")`, 3000)) === true);
    await mode("control");
  };

  // Run before the page's own code: `ear()` is the peak of what reaches the
  // speakers now, once something is joined to them.
  const EAR = `if (window === top) {
    const connect = AudioNode.prototype.connect;
    AudioNode.prototype.connect = function (to, ...rest) {
      if (to === this.context.destination) {
        const ear = new AnalyserNode(this.context, { fftSize: 8192 });
        connect.call(this, ear);
        globalThis.ear = () => { const heard = new Float32Array(ear.fftSize); ear.getFloatTimeDomainData(heard); return Math.max(...heard.map(Math.abs)); };
      }
      return connect.call(this, to, ...rest);
    };
  }`;

  // Signal's set plays: silent until Play, then heard, its rig left as it was;
  // `?mode=control` stays silent and fetches no engine.
  const setHeardWalk = async (app, tag, origin) => {
    const { identifier } = await page("Page.addScriptToEvaluateOnNewDocument", { source: EAR });
    const fetched = () => js(`performance.getEntriesByType("resource").map((e) => new URL(e.name).pathname).filter((path) => path.includes("/engine/"))`);
    for (const mode of ["", "&mode=control"]) {
      await page("Page.navigate", { url: `${origin}/setlists/Sunday%20Morning?fixture&song=2${mode}` });
      await until(`!!document.querySelector("[data-home-press=open-view]")`, 60000);
      await js(`document.querySelector("[data-home-press=open-view]").click()`);
      const ready = await until(`!!document.querySelector("[data-home-press=play-song]")`, 10000);
      check(`${tag}${mode}: the rig in a set has the song's Play`, ready === true);
      if (!mode) await shot(`${tag.replace(" ", "-")}-set`);
      check(`${tag}${mode}: nothing of the sound is fetched before Play`, (await fetched()).length === 0);
      const play = () => page("Runtime.evaluate", { expression: `document.querySelector("[data-home-press=play-song]").click()`, userGesture: true });
      await play();
      if (mode) {
        await wait(4000);
        check(`${tag}${mode}: silent, and no engine fetched`, (await fetched()).length === 0 && !(await js(`!!globalThis.ear`)));
        continue;
      }
      const heard = await until(`document.documentElement.dataset.engine === "open" && globalThis.ear?.() > 0.001 && globalThis.ear()`, 30000);
      check(`${tag}: the song is heard`, heard > 0.001, `peak ${heard}, engine ${await js(`document.documentElement.dataset.engine`)}`);
      check(`${tag}: its rig isn't moved into the song's engine`, (await js(`!document.documentElement.dataset.signalMounted`)) === true);
      await play();
      check(`${tag}: Pause silences it`, (await until(`globalThis.ear() === 0`, 5000)) === true);
      await play();
      check(`${tag}: Play again is heard again`, (await until(`globalThis.ear() > 0.001`, 8000)) === true);
      await js(`history.back()`);
      const left = await until(`!!document.querySelector("[data-home-press=open-view]")`, 5000);
      await wait(500);
      check(`${tag}: the browser's Back leaves the rig, and the app is still there`, left === true && !(await js(`document.body.innerText.includes("couldn't open")`)));
    }
    await page("Page.removeScriptToEvaluateOnNewDocument", { identifier });
  };

  // Ignition's sound: the song's reference alone, from the first Play; and its
  // lights, which run by the page's clock, sound or none.
  const heardWalk = async (app, tag, origin) => {
    // The page tells the stage where the song is: `song` its seconds while
    // it plays, else null. What it was told and when, as the stage hears it
    // (its own drawing is slow where a browser has no graphics card).
    const listen = `(() => {
      const stage = document.getElementById("ignition-stage-frame")?.contentWindow;
      if (stage?.document.getElementById("ignition-stage-host")?.dataset.stage !== "drawn") return false;
      globalThis.told = [];
      stage.addEventListener("message", ({ data }) => {
        if (data?.at !== undefined) told.push([performance.now() / 1000, data.song, data.at]);
      });
      return true;
    })()`;
    const { identifier } = await page("Page.addScriptToEvaluateOnNewDocument", { source: EAR });
    for (const mode of ["", "&mode=control"]) {
      await page("Page.navigate", { url: `${origin}/?fixture${mode}` });
      await until(app.shows(app.view[0]), 60000);
      check(`${tag}${mode}: the stage draws before Play`, (await until(listen, 60000)) === true);
      const fetched = () => js(`performance.getEntriesByType("resource").map((e) => new URL(e.name).pathname).filter((path) => path.includes("/engine/"))`);
      check(`${tag}${mode}: nothing of the sound is fetched before Play`, (await fetched()).length === 0);
      await page("Runtime.evaluate", { expression: `document.querySelector("[data-home-press=play-song]").click()`, userGesture: true });
      // With no graphics card, the stage's first lit frame can take ten seconds.
      const moves = await until(`told.some(([, song]) => song > 0.3)`, 60000);
      check(`${tag}${mode}: the lights go on Play`, moves === true);
      // The seconds the lights are at, against the world's, while the sound opens and after.
      await wait(6000);
      const seen = (await js(`told`)).filter(([, song]) => song !== null);
      const off = seen.map(([now, at]) => at - now);
      const apart = Math.max(...off) - Math.min(...off);
      const back = Math.min(0, ...seen.slice(1).map(([, at], n) => at - seen[n][1]));
      const longest = Math.max(...seen.slice(1).map(([now], n) => now - seen[n][0]));
      check(`${tag}${mode}: the lights keep the clock's time`, seen.length > 0 && apart < 0.25 && back > -0.001, `told ${seen.length} times, ${apart.toFixed(3)} s apart at most, ${(-back).toFixed(3)} s back at most, ${longest.toFixed(3)} s between two at most`);
      if (mode) {
        check(`${tag}${mode}: silent, and no engine fetched`, (await fetched()).length === 0 && !(await js(`!!globalThis.ear`)));
        continue;
      }
      const heard = await until(`document.documentElement.dataset.engine === "open" && globalThis.ear?.() > 0.001 && globalThis.ear()`, 20000);
      check(`${tag}: the reference is heard`, heard > 0.001, `peak ${heard}, engine ${await js(`document.documentElement.dataset.engine`)}`);
      await press("[data-home-press=play-song]");
      check(`${tag}: Pause silences it`, (await until(`globalThis.ear() === 0`, 5000)) === true);
      // Told it stopped, then the place it stopped at.
      await until(`told.at(-1)[1] === null`, 20000);
      await wait(3000);
      const held = await js(`told.at(-1)`);
      await wait(800);
      const after = await js(`told.at(-1)`);
      check(`${tag}: and holds the lights`, held[1] === null && after[1] === null && after[2] === held[2], `at ${held[2]}, then ${after[2]}`);
      await press("[data-home-press=play-song]");
      check(`${tag}: Play again is heard again`, (await until(`globalThis.ear() > 0.001`, 8000)) === true);
    }
    await page("Page.removeScriptToEvaluateOnNewDocument", { identifier });
  };

  // An app that is its view alone (Ignition): its own window, on the busk
  // page at once, the set loaded; each page opens from the phone's foot or
  // the desktop's bar; Home lists the set and loads another; no Overview,
  // Open, Back or places; a link to another app's place lands there too.
  const aloneWalk = async (app, tag, label, origin) => {
    const landed = await until(app.shows(app.view[0]), 20000);
    check(`${tag}: lands on the busk page`, landed === true);
    const goTo = (tab) => js(`(() => {
      const bar = document.querySelector(${JSON.stringify(`[data-page=${tab.toLowerCase()}]`)});
      const foot = [...document.querySelectorAll(".as-pill-tab")].find((b) => b.innerText.trim() === ${JSON.stringify(tab)});
      const at = bar ?? foot; at?.click(); return !!at; })()`);
    const pages = await js(`document.querySelectorAll(".as-pill-tab").length || document.querySelectorAll("[data-ignition-window] [data-page]").length`);
    check(`${tag}: ${app.view.join(" · ")}`, pages === app.view.length, `${pages} pages`);
    const nothingInFront = await js(`!document.querySelector("[data-home-press=open-view]") && !document.querySelector("[data-home-press=back]") && !document.querySelector("[data-home-sidebar]") && !document.querySelector("[data-home-pill]")`);
    check(`${tag}: no Overview, Open, Back, places or second foot`, nothingInFront === true);
    if (label === "desktop") {
      const tabs = await js(`[...document.querySelectorAll("[data-tab]")].map((b) => b.dataset.tab)`);
      check(`${tag}: the set's songs are the window's tabs`, tabs.length > 1, tabs.join(" · "));
    }
    await press("[data-strip-press=home]");
    const named = await until(`document.querySelector("[data-ignition-home]")?.innerText.includes("Sunday Morning")`, 10000);
    check(`${tag}: Home names the set`, named === true);
    await wait(300);
    await shot(`${app.name}-${label}-home`);
    await press("[data-home-press=load-set]");
    const sheet = await until(`(() => { const s = [...document.querySelectorAll("[data-home-sets-sheet] [data-home-set]")].map((b) => b.dataset.homeSet); return s.length && s; })()`, 10000);
    check(`${tag}: Load lists the sets and Realtime`, !!sheet && sheet.includes("Sunday Morning") && sheet.includes("realtime"), sheet ? sheet.join(" · ") : "no sheet");
    await wait(400);
    await shot(`${app.name}-${label}-load-a-setlist`);
    await js(`document.querySelector(".ln-scrim")?.click()`);
    await until(`!document.querySelector("[data-home-sets-sheet]")`, 5000);
    // Another song, from Home: the window follows it, and back.
    for (const song of ["Paper Boats", "Steady Ground"]) {
      if (!(await js(`!!document.querySelector("[data-home-song]")`))) await press("[data-strip-press=home]");
      await until(`!!document.querySelector("[data-home-song]")`, 5000);
      await js(`[...document.querySelectorAll("[data-home-song]")].find((b) => b.dataset.homeSong === ${JSON.stringify(song)})?.click()`);
      const open = await until(`!document.querySelector("[data-home-song]") && (document.querySelector("[data-tab-open=true]")?.dataset.tab ?? document.querySelector("[data-strip-press=home]")?.innerText ?? "").includes(${JSON.stringify(song)})`, 10000);
      check(`${tag}: Home opens ${song}`, open === true);
    }
    for (const tab of app.view) {
      await goTo(tab);
      const here = await until(app.shows(tab), 30000);
      check(`${tag}: ${tab} shows its page`, here === true, here ? "" : `on ${await js(`document.querySelector("[data-page-shown]")?.dataset.pageShown ?? "none"`)}`);
      if (tab === app.view[0]) {
        const host = `document.getElementById("ignition-stage-frame")?.contentDocument?.getElementById("ignition-stage-host")`;
        const stage = await until(`(() => { const h = ${host}; const s = h?.dataset.stage; return (s === "drawn" || s?.startsWith("failed")) && { ...h.dataset }; })()`, 120000);
        check(`${tag}: the stage draws`, stage?.stage === "drawn", stage ? `${stage.stage}, ${stage.pictures} picture(s), fed ${stage.fed}, ${stage.lit} lit` : "no stage");
        await wait(1500);
      } else {
        await wait(400);
      }
      await shot(`${app.name}-${label}-${tab.toLowerCase()}`);
    }
    await historyWalk(app, tag, app.shows);
    if (!live) await heardWalk(app, tag, origin);
    await page("Page.navigate", { url: `${origin}${app.foreign}?fixture` });
    const foreign = await until(app.shows(app.view[0]), 60000);
    check(`${tag}: ${app.foreign} (another app's) lands on the busk page`, foreign === true);
  };

  // An app whose home is its rig (Signal): the rig's screen at once, with no
  // Overview, Open, Back or places in front of it; at the desktop's width
  // Load starts the rig, Unload stops it and each of its views shows; a link
  // to another app's place opens Home and says where it lives.
  const rigWalk = async (app, tag, label, origin) => {
    const landed = await until(`!!document.querySelector("[data-signal-rig-first]") && !!document.querySelector("[data-signal-load]")`, 30000);
    check(`${tag}: lands on the rig, Load in reach`, landed === true, landed ? "" : (await js(`document.body.innerText.slice(0, 160)`)).replace(/\s+/g, " "));
    const nothingInFront = await js(`!document.querySelector("[data-home-press=open-view]") && !document.querySelector("[data-home-press=back]") && !document.querySelector("[data-home-sidebar]") && !document.querySelector("[data-home-pill]")`);
    check(`${tag}: no Overview, Open, Back or places in front of it`, nothingInFront === true);
    await wait(600);
    await shot(`${app.name}-${label}-rig`);
    if (label === "phone") {
      // Loaded, it says which of the rig isn't on the web: no picture of the chain does here.
      await press("[data-signal-load]");
      const without = await until(`document.querySelector("[data-signal-desktop-only]")?.innerText`, 30000);
      check(`${tag}: a loaded rig says what isn't available on the web`, /aren't available on the web/.test(without ?? ""), without ? "" : "nothing said");
      await shot(`${app.name}-${label}-loaded`);
      await press("[data-signal-unload]");
      await until(`document.querySelector("[data-signal-rig-row]")?.dataset.signalRigRow === "controller"`, 5000);
      // Its pages, by the tabs at the foot; back on the first at the end.
      for (const tab of ["Switches", "Macros", "Browser", "Signal"]) {
        const pressed = await press(`[data-signal-to=${tab}]`);
        const here = pressed && (await until(`(document.querySelector("[data-signal-tab=${tab}]")?.innerText.trim().length ?? 0) > 0`, 15000));
        const across = await js(`document.documentElement.scrollWidth <= innerWidth`);
        check(`${tag}: ${tab} shows its page, no wider than the phone`, here === true && across === true, pressed ? "" : `no [data-signal-to=${tab}]`);
        await wait(400);
        await shot(`${app.name}-${label}-${tab.toLowerCase()}`);
      }
    }
    if (label === "phone") {
      const shown = (tab) => `document.querySelector("[data-signal-to=${tab}]")?.getAttribute("aria-current") === "page"`;
      await js(`history.back()`);
      const back = await until(shown("Browser"), 10000);
      check(`${tag}: the browser's Back goes from Signal to Browser`, back === true, await js(`location.href`));
      await page("Page.reload", {});
      await wait(500);
      const again = await until(shown("Browser"), 30000);
      check(`${tag}: a reload stays on Browser`, again === true, await js(`location.href`));
    }
    if (label === "desktop") {
      await press("[data-signal-load]");
      const loaded = await until(`document.querySelector("[data-signal-rig-row]")?.dataset.signalRigRow === "loaded" || document.querySelector("[data-signal-live=unavailable]")?.innerText`, 30000);
      check(`${tag}: Load starts the rig`, loaded === true, String(loaded ?? (await js(`document.querySelector("[data-signal-rig-row]")?.innerText ?? "no row"`))).replace(/\s+/g, " "));
      // The factory's amps and pedals aren't on the web: each says so, and none is asked for.
      const says = await until(`document.querySelector("[data-signal-icon=warning][data-signal-icon-state=warn]")?.title`, 5000);
      check(`${tag}: an amp it hasn't says it isn't available on the web`, /isn't available on the web/.test(says ?? ""), String(says ?? "nothing said").slice(0, 200));
      const asked = requests.filter(isCapture);
      check(`${tag}: no capture is asked for`, asked.length === 0, asked.length ? asked.slice(0, 3).join(" ") : `${requests.length} requests`);
      await wait(400);
      await shot(`${app.name}-${label}-loaded`);
      await press("[data-signal-unload]");
      check(`${tag}: Unload stops it`, (await until(`document.querySelector("[data-signal-rig-row]")?.dataset.signalRigRow === "controller"`, 5000)) === true);
      for (const [view, shows] of app.rig) {
        const pressed = await press(`[data-foot=${view}]`);
        const here = pressed && (await until(`!!document.querySelector(${JSON.stringify(shows)})`, 15000));
        check(`${tag}: ${view} shows its view`, here === true, pressed ? (here ? "" : `no ${shows}`) : `no [data-foot=${view}]`);
        await wait(400);
        await shot(`${app.name}-${label}-${view}`);
      }
    }
    if (!live && label === "desktop") await setHeardWalk(app, tag, origin);
    await page("Page.navigate", { url: `${origin}${app.foreign}?fixture` });
    const lands = await until(`(() => { const note = document.querySelector("[data-note]")?.textContent ?? ""; return / is in /.test(note) && note; })()`, 60000);
    check(`${tag}: ${app.foreign} (another app's) opens Home and says where it lives`, !!lands, lands || "no note");
  };

  // Signed out on the rig's page: its setlists open over it and say how to keep
  // them, and Home there is the rig again. The button is the foot bar's on a
  // wide window, the last of the tabs on a phone.
  const setsOverRig = async (tag) => {
    const button = "[data-foot=way-out], [data-signal-to=Setlists]";
    const there = await until(`!!document.querySelector(${JSON.stringify(button)})`, 60000);
    check(`${tag}: signed out, the rig has a Setlists button`, there === true, there ? "" : live ? "none: is this deploy older than main?" : "none");
    if (!there) return;
    await press(button);
    const asks = await until(`[...document.querySelectorAll("[data-over-rig=true] [data-sign-in] button")].map((b) => b.innerText).find((words) => words === "Sign in")`, 60000);
    check(`${tag}: signed out, the rig's Setlists shows Sign in`, asks === "Sign in", asks || "none");
    await press("[data-over-rig=true] [data-home-place=Home]");
    const again = await until(`!!document.querySelector("[data-over-rig=false]") && getComputedStyle(document.querySelector("[data-signal-rig-first]")).visibility === "visible"`, 10000);
    check(`${tag}: Home is the rig again`, again === true, "");
  };

  // What only a deploy has (APPS_LIVE): headers, the SPA fallback, config.json,
  // and Sign in going to the issuer with this app's own callback.
  const deployed = async (app, origin) => {
    const tag = `${app.name} live`;
    const html = (response) => /text\/html/.test(response.headers.get("content-type") ?? "");
    const isolated = (response) => response.headers.get("cross-origin-opener-policy") === "same-origin" && response.headers.get("cross-origin-embedder-policy") === "require-corp";
    // `/` is the landing page; the app, its home and its deep links, is one page.
    // Each is answered where it's asked (no redirect), whatever the path.
    const root = await fetch(origin + "/", { redirect: "manual" });
    const rootText = await root.text();
    // The app's own page starts its bundle; its landing page has nothing of it.
    const startsApp = /<script[^>]+src=["'][^"']*\/assets\/[^"']+\.js["']/;
    check(`${tag}: / is the landing page (200, html, not a redirect)`, root.status === 200 && html(root) && rootText.includes('href="/_site/site.css"') && !startsApp.test(rootText), `${root.status} ${root.headers.get("content-type")}`);
    const index = await fetch(origin + "/index.html", { redirect: "manual" });
    check(`${tag}: /index.html is the same page`, index.status === 200 && (await index.text()) === rootText, String(index.status));
    const home = await fetch(origin + "/home", { redirect: "manual" });
    const homeText = await home.text();
    check(`${tag}: /home is the app`, home.status === 200 && html(home) && startsApp.test(homeText), `${home.status} ${home.headers.get("content-type")}`);
    check(`${tag}: COOP/COEP on / and /home`, isolated(root) && isolated(home), `${root.headers.get("cross-origin-opener-policy")} / ${root.headers.get("cross-origin-embedder-policy")}`);
    for (const path of ["/auth/callback?code=x&state=y", "/setlists/some-id", "/setlists/some-id/lyrics", "/s/some-org/some-token", "/any/other/path"]) {
      const response = await fetch(origin + path);
      check(`${tag}: ${path.split("?")[0]} is the app (SPA fallback)`, response.status === 200 && html(response) && (await response.text()) === homeText, String(response.status));
    }
    // A file that isn't there is a 404, never the page (a missing optional JSON is not HTML).
    for (const path of ["/assets/no-such-file.js", "/stage/no-such.json", "/engine/no-such.wasm", "/signal/no-such.js", "/_site/no-such.css"]) {
      const response = await fetch(origin + path);
      check(`${tag}: ${path} is a 404`, response.status === 404, String(response.status));
    }
    const config = await fetch(origin + "/config.json");
    const settings = config.ok ? await config.json().catch(() => null) : null;
    check(`${tag}: config.json names Drive`, settings?.drive === "/studio/api", config.ok ? JSON.stringify(settings) : String(config.status));
    check(`${tag}: config.json's callback is /auth/callback`, (settings?.callback ?? "/auth/callback") === "/auth/callback", settings?.callback ?? "(default)");
    // The page names its script; the script names the wasm it loads.
    const script = homeText.match(/["'(]([^"'()\s]*\/assets\/[^"'()\s]+\.js)/)?.[1];
    const glue = script ? await (await fetch(new URL(script, origin + "/"))).text() : "";
    const wasm = glue.match(/\/assets\/[A-Za-z0-9_.-]+\.wasm/)?.[0] ?? null;
    if (wasm) {
      const response = await fetch(origin + wasm, { method: "HEAD" });
      check(`${tag}: .wasm is application/wasm and immutable`, response.headers.get("content-type") === "application/wasm" && /immutable/.test(response.headers.get("cache-control") ?? ""), `${response.status} ${response.headers.get("content-type")} ${wasm}`);
      const br = await fetch(origin + wasm, { method: "HEAD", headers: { "accept-encoding": "br" } });
      check(`${tag}: .wasm is sent brotli-compressed as it is`, br.headers.get("content-encoding") === "br", String(br.headers.get("content-encoding")));
    } else check(`${tag}: found a .wasm to check`, false, `no wasm named by ${script ?? "any script"}`);
    const drive = await fetch(origin + "/studio/api/orgs");
    check(`${tag}: Drive's API answers at /studio/api`, drive.status < 500 && drive.status !== 404 && !html(drive), String(drive.status));
    // Sign in (nobody is): to the issuer, with this app's callback.
    await page("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    if (app.rigFirst) {
      // Its home is the rig, signed out too: nothing to sign in for.
      await page("Page.navigate", { url: origin + "/home" });
      const rig = await until(`!!document.querySelector("[data-signal-rig-first]") && !document.querySelector("[data-sign-in]")`, 60000);
      check(`${tag}: signed out, /home is the rig (no Sign in)`, rig === true, rig ? "" : (await js(`document.body.innerText.slice(0, 120)`)).replace(/\s+/g, " "));
      await setsOverRig(tag);
    }
    await page("Page.navigate", { url: origin + (app.signIn ?? "/home") });
    const button = await until(`document.querySelector("[data-sign-in] button")?.innerText`, 60000);
    check(`${tag}: signed out, ${app.signIn ?? "/home"} shows Sign in`, button === "Sign in", button ?? "none");
    if (button) {
      await js(`document.querySelector("[data-sign-in] button").click()`);
      const at = await until(`location.origin !== ${JSON.stringify(origin)} && location.href`, 20000);
      // Signed out, the issuer sends the browser on to its /login with the
      // authorize request it was given as `return_to`: that is what the app asked.
      const landed = at ? new URL(at) : null;
      const wanted = landed?.searchParams.get("return_to") ? new URL(landed.searchParams.get("return_to"), landed.origin) : landed;
      const back = wanted?.searchParams.get("redirect_uri");
      check(`${tag}: Sign in goes to the issuer, back to ${origin}/auth/callback`, back === origin + "/auth/callback" && wanted.searchParams.get("code_challenge_method") === "S256", at ? `${landed.origin}${landed.pathname} → ${wanted.pathname} client_id=${wanted.searchParams.get("client_id")} redirect_uri=${back}` : "stayed");
      await wait(2500);
      await shot(`${app.name}-live-signin`);
      // The way back, as far as it goes without a login: the issuer sends the
      // browser to the callback with the state it was given. Here it declines
      // (`error=access_denied`): the app on this origin takes the state it
      // stored, reads the refusal and says so (a real code is traded the same way).
      const state = wanted?.searchParams.get("state");
      if (state) {
        await page("Page.navigate", { url: `${origin}/auth/callback?error=access_denied&state=${encodeURIComponent(state)}` });
        const failed = await until(`document.querySelector("[data-opening-failed]")?.textContent`, 60000);
        check(`${tag}: the callback comes back to this app (reads the issuer's answer)`, !!failed && /declin/i.test(failed), String(failed ?? "no app page").slice(0, 120));
        await shot(`${app.name}-live-callback`);
      }
    }
  };

  // Back and resume from a song on a phone or tablet.
  const setWalk = async (app, tag, label, chosen, routes) => {
    await press("[data-touch=more]");
    await press("[data-touch=sessions]");
    const home = await until('!!document.querySelector("[data-library-resume]")', 10000);
    check(`${tag}: Back keeps the song in Home`, home === true);
    await shot(`${app.name}-${label}-sessions`);
    const activePlace = place => until(`document.querySelector('[data-home-foot] [data-home-place="${place}"]')?.getAttribute("aria-current") === "page"`, 5000);
    await press("[data-home-foot] [data-home-place=Home]");
    check(`${tag}: Home stays over the song`, await activePlace("Home") && await js('!!document.querySelector("[data-library-resume]")'));
    await press("[data-home-foot] [data-home-place=Setlists]");
    check(`${tag}: Setlists is marked`, await activePlace("Setlists"));
    check(`${tag}: Setlists lists live sets`, await until('!!document.querySelector("[data-home-setlist]")', 10000));
    await press("[data-home-foot] [data-home-place=Sessions]");
    check(`${tag}: Sessions is marked`, await activePlace("Sessions"));
    await press("[data-library-resume]");
    check(`${tag}: returns to the same page`, await until(chosen(routes[0]), 10000));
  };

  // Session on a phone or a tablet (session-touch): each of its pages, and
  // what a thumb does there: play, jump, loop, along the song, a fader, mute,
  // undo, a group, the arrangement zoomed, a strip's effects and back, the
  // bars hidden and the foot of another mode.
  const touchWalk = async (app, tag, label) => {
    const visited = new Set();
    const go = async (tab, shows) => {
      await press(`[data-touch-tab=${tab}]`);
      const here = await until(`!!document.querySelector(${JSON.stringify(shows)})`, 30000);
      check(`${tag}: ${tab} shows its page`, here === true, here ? "" : `on ${await js(`document.querySelector("[data-session-touch]")?.dataset.sessionTouch`)}`);
      const wide = await js(`[document.querySelector(".st").getBoundingClientRect().width, innerWidth, document.documentElement.scrollWidth]`);
      check(`${tag}: ${tab} is as wide as the screen`, wide[0] === wide[1] && wide[2] <= wide[1], wide.join(" "));
      const bars = await js(`[...document.querySelectorAll(".st-progress [data-progress-song]")].map(b => b.getBoundingClientRect().height)`);
      check(`${tag}: ${tab} has one shared 20 px progress bar`, bars.length === 1 && bars[0] === 20, bars.join(" "));
      // Only the rack phase line uses a 40 px high target around a 22 px drawing.
      const small = await js(`[...document.querySelectorAll(".st button")]
        .filter(b => !b.closest(".st-arr, .st-extra"))
        .map(b => [b.getBoundingClientRect(), b])
        .filter(([r, b]) => {
          const phase = b.matches(".rack-head > .rack-fold, .rack-head > .rack-power");
          const width = b.closest(".st-topbar") || phase ? 40 : 44;
          return r.width && (r.width < width || r.height < (phase ? 40 : 43));
        })
        .map(([r, b]) => (b.dataset.touch ?? b.className) + " " + Math.round(r.width) + "x" + Math.round(r.height))`);
      check(`${tag}: ${tab}'s buttons are a thumb's`, small.length === 0, small.slice(0, 5).join(", "));
      const header = await js(`(() => {
        const bar = document.querySelector(".st-topbar");
        const buttons = [...bar.querySelectorAll("button")].map(b => b.getBoundingClientRect());
        const right = ["[data-touch=position]", "[data-touch=line]", "[data-track-views=open]", "[data-touch=more]"];
        return right.every(selector => bar.querySelector(selector)) && bar.getBoundingClientRect().height === 44 && buttons.every((r, i) =>
          r.left >= 0 && r.right <= innerWidth && (!i || r.left >= buttons[i - 1].right - 0.5));
      })()`);
      check(`${tag}: ${tab} header fits without overlapping`, header);
      if (!visited.has(tab)) {
        visited.add(tab);
        await press("[data-touch=more]");
        check(`${tag}: ${tab} opens More with history and progress`, await until(
          '["undo", "redo", "progress"].every(k => document.querySelector("[data-touch=" + k + "]"))', 3000) === true);
        await press("[data-touch=sheet-away]");
        await until('!document.querySelector("[data-touch=sheet-away]")', 3000);
        await press("[data-track-views=open]");
        check(`${tag}: ${tab} opens track views`, await until('!!document.querySelector("[data-track-view=Overview]")', 3000) === true);
        if (tab === "Listen") {
          await js(`[...document.querySelectorAll(".track-views button")].find(b => b.textContent.includes("Save current"))?.click()`);
          await until('!!document.querySelector(".track-views input")', 3000);
          await js(`(() => {
            const field = document.querySelector(".track-views input");
            if (!field) return;
            field.value = "Browser";
            field.dispatchEvent(new Event("input", { bubbles: true }));
          })()`);
          await until('!!document.querySelector(".track-views input + button:enabled")', 3000);
          await press(".track-views input + button");
          check(`${tag}: save the current view by name`, await until('!!document.querySelector("[data-track-view=Browser]")', 3000) === true);
        }
        // The live pages show a different song.
        const view = app.touch.includes(tab) ? "Browser" : "Overview";
        const recalled = await press(`[data-track-view=${view}]`);
        check(`${tag}: ${tab} recalls a view and closes the picker`, recalled && await until('!document.querySelector(".track-views")', 3000) === true);
      }
    };
    const at = `document.querySelector("[data-touch=position]")?.textContent`;
    const tap = (what) => js(`document.querySelector(${JSON.stringify(what)})?.click()`);
    const undoFromMore = async () => {
      await tap("[data-touch=more]");
      await until('!!document.querySelector("[data-touch=undo]:enabled")', 3000);
      await tap("[data-touch=undo]");
      check(`${tag}: Undo stays open for another step`, await js('!!document.querySelector("[data-touch=redo]")'));
      await tap("[data-touch=sheet-away]");
    };
    await go("Listen", "[data-session-touch=Play] [data-review] input");
    await shot(`${app.name}-${label}-listen`);
    const section = await js(`(() => {
      const all = [...document.querySelectorAll("[data-wave-section]")];
      const b = all.find(b => b.getAttribute("aria-current") !== "true" && b.getBoundingClientRect().width > 24) || all[0];
      const r = b.getBoundingClientRect();
      return [r.x + r.width / 2, r.y + r.height / 2, b.dataset.waveSection];
    })()`);
    await page("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: section[0], y: section[1] }] });
    await page("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    check(`${tag}: a section pressed is the one now`, (await until(`document.querySelector('[data-wave-section][aria-current=true]')?.dataset.waveSection === ${JSON.stringify(section[2])}`, 5000)) === true);
    // Once it's there, not on its way.
    await wait(300);
    const first = await js(`(() => { const b = document.querySelector(".st-progress [data-progress-section]"); const r = b.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2, b.title]; })()`);
    await page("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: first[0], y: first[1] }] });
    await page("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    check(`${tag}: tapping the shared bar jumps to its section`, (await until(`document.querySelector("[data-touch-now]")?.dataset.touchNow === ${JSON.stringify(first[2])}`, 3000)) === true, first[2]);
    const stopped = await js(at);
    await tap("[data-touch=play]");
    check(`${tag}: Play plays`, (await until(`${at} !== ${JSON.stringify(stopped)}`, 8000)) === true, `${stopped} -> ${await js(at)}`);
    const wave = await js(`[document.querySelector("[data-mix-wave]")?.getBoundingClientRect().height, document.querySelectorAll("[data-wave-section]").length]`);
    check(`${tag}: the wave has section names`, wave[0] > 100 && wave[1] > 0, wave.join(" "));
    await tap("[data-touch=loop]");
    check(`${tag}: the section loops`, (await until(`document.querySelector("[data-touch=loop]")?.getAttribute("aria-pressed") === "true"`, 3000)) === true);
    await tap("[data-touch=loop]");
    await shot(`${app.name}-${label}-play`);
    // Along the song: a finger let go further on is there, on a bar.
    const song = await js(`(() => { const r = document.querySelector(".st-progress [data-progress-song]").getBoundingClientRect(); return [r.x, r.y + r.height / 2, r.width]; })()`);
    const along = (type, through) => page("Input.dispatchMouseEvent", { type, x: song[0] + song[2] * through, y: song[1], button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1 });
    await along("mousePressed", 0.2);
    for (const through of [0.3, 0.45, 0.6]) await along("mouseMoved", through);
    await wait(100);
    const shown = await js(at);
    check(`${tag}: a finger along the song shows the bar it is on`, /^[0-9]+\.1\.00$/.test(shown), shown);
    await along("mouseReleased", 0.6);
    const through = () => js(`Number(document.querySelector(".st-progress [data-progress-through]")?.dataset.progressThrough)`);
    await wait(200);
    check(`${tag}: and goes there let go`, Math.abs((await through()) - 0.6) < 0.05, String(await through()));

    // Press the shared canvas row, then read the result from the same
    // track's mixer controls. aria-valuenow is the normalized fader position.
    const tracks = "[data-session-touch=Tracks] [data-lanes=origin]";
    const drums = `document.querySelector("[data-mixer] [data-touch-strip=Drums]")`;
    const fader = `${drums}?.querySelector("[data-touch-fader]")`;
    const position = `parseFloat(${fader}?.getAttribute("aria-valuenow"))`;
    const muted = `${drums}?.querySelector("[data-touch=mute]")?.getAttribute("aria-pressed")`;
    const mix = "[data-session-touch=Mix] [data-mixer] [data-touch-strip=Drums] [data-touch-fader]";
    await go("Mix", mix);
    check(`${tag}: the shared mixer pins the master`, await js(`!!document.querySelector("[data-touch-master] [data-mixer] canvas")`));
    // Let the virtualized bank lay out after closing the picker.
    await wait(300);
    await mixerBank(tag, true);
    const was = await js(position);
    await go("TCP", tracks);
    check(`${tag}: it plays on from page to page`, (await js(`document.querySelector("[data-touch=play]")?.getAttribute("aria-label")`)) === "Pause");
    await wait(300);
    await shot(`${app.name}-${label}-tcp-group`);
    const panel = await js(`(() => { const r = document.querySelector("[data-timeline-zoom]").getBoundingClientRect(); return [r.x, r.y, r.width]; })()`);
    const point = (type, x, y) => page("Input.dispatchMouseEvent", { type, x: panel[0] + x, y: panel[1] + y, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1 });
    const touch = async (x, y) => {
      await point("mousePressed", x, y);
      await point("mouseReleased", x, y);
      await wait(200);
    };
    const folded = `Number(document.querySelector("[data-folded]")?.dataset.folded)`;
    // Chart opens with CHORD and Bells visible. Fold it to bring Drums up.
    await touch(22, 30);
    check(`${tag}: the chart folder closes`, (await until(`${folded} === 1`, 3000)) === true);
    // A 72 px row and a one-pixel divider. Rest on the fader past the
    // long press (450 ms), then drag it: a page that draws slowly sees
    // any drag that late, and it must still be the fader's (#2976).
    const row = (index) => 73 * index + 36;
    const swipe = async (x, y, dx, dy, hold = 0) => {
      const move = (type, t) => page("Input.dispatchTouchEvent", {
        type, touchPoints: type === "touchEnd" ? [] : [{ x: x + dx * t, y: y + dy * t }],
      });
      await move("touchStart", 0);
      if (hold) await wait(hold);
      for (let step = 1; step <= 6; step++) await move("touchMove", step / 6);
      await move("touchEnd", 1);
      await wait(200);
    };
    // The row's fader lies flat under the name: its cap goes left to turn down.
    await swipe(panel[0] + panel[2] - 216, panel[1] + row(1) + 12, -60, 0, 600);
    await touch(panel[2] - 67, row(1));
    await shot(`${app.name}-${label}-tcp`);
    await touch(22, 30);
    check(`${tag}: a group opens on its tracks`, (await until(`${folded} === 0`, 3000)) === true);
    await touch(panel[2] - 118, row(2));
    check(`${tag}: FX on a track shows its effects`, (await until(`!!document.querySelector("[data-session-touch=Fx] [data-touch-whole=Bells]")`, 3000)) === true);
    check(`${tag}: as macros first`, (await until(`!!document.querySelector("[data-session-touch=Fx] [data-macro-page] [data-macro]")`, 3000)) === true);
    await tap("[data-touch=more]");
    await until('!!document.querySelector("[data-touch=leave]")', 3000);
    await tap("[data-touch=leave]");
    check(`${tag}: Back from there is the page it was pressed on`, (await until(`!!document.querySelector("[data-session-touch=Tracks]")`, 3000)) === true);

    await go("Mix", mix);
    check(`${tag}: dragging a track row's fader left turns the track down`, (await js(position)) < was, `${was} -> ${await js(position)}`);
    check(`${tag}: Mute mutes`, (await js(muted)) === "true");
    const slot = await js(`(() => { const r = ${fader}.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
    const louder = await js(position);
    await swipe(slot[0], slot[1], 0, 72);
    check(`${tag}: an upright fader dragged down turns down`, (await js(position)) < louder, `${louder} -> ${await js(position)}`);
    await shot(`${app.name}-${label}-mix`);
    await undoFromMore();
    check(`${tag}: and Undo turns it up again`, (await until(`${position} === ${louder}`, 3000)) === true, `${await js(position)}`);
    await go("Inspector", "[data-session-touch=Inspector] [data-inspector]");
    await go("FX", "[data-session-touch=Fx] [data-touch-whole]");
    await shot(`${app.name}-${label}-fx`);

    await go("Arrange", "[data-session-touch=Arrange] [data-lanes=origin]");
    const zoom = `Number(document.querySelector("[data-timeline-zoom]").dataset.timelineZoom)`;
    const narrow = await js(zoom);
    await page("Input.dispatchMouseEvent", { type: "mouseWheel", x: 200, y: 350, deltaX: 0, deltaY: -320, modifiers: 2 });
    check(`${tag}: the arrangement zooms`, (await until(`${zoom} > ${narrow}`, 3000)) === true, `${narrow} -> ${await js(zoom)} px/s`);
    await wait(300);
    await shot(`${app.name}-${label}-arrange`);

    // A horizontal swipe on a floating name opens the attached panel.
    // The lanes' origin is also the splitter, even when the song is zoomed.
    const lanes = `document.querySelector("[data-session-touch=Arrange] [data-lanes=origin]").getBoundingClientRect()`;
    const edge = await js(`[${lanes}.x, ${lanes}.y, ${lanes}.width]`);
    check(`${tag}: lanes start at the left edge`, edge[0] === panel[0] && edge[2] === panel[2]);
    await swipe(edge[0] + 24, edge[1] + 10, 200, 0);
    const split = await js(`${lanes}.x`);
    check(`${tag}: the panel opens beside the lanes`, split - edge[0] === 180 && split <= edge[0] + edge[2] / 2, String(split));
    await shot(`${app.name}-${label}-panel`);
    await swipe(split - 10, edge[1] + 10, -150, 0);
    check(`${tag}: swiping back restores the full lanes`, await js(`${lanes}.width === ${edge[2]}`));

    // Undo the mute from Arrange, then the whole TCP drag from Mix.
    await undoFromMore();
    await go("TCP", tracks);
    check(`${tag}: TCP kept the open group`, (await js(folded)) === 0);
    await go("Mix", mix);
    check(`${tag}: Undo takes the mute back`, (await until(`${muted} === "false"`, 3000)) === true);
    await undoFromMore();
    await until(`${position} === ${was}`, 3000);
    check(`${tag}: a drag is one step of undo`, (await js(position)) === was, `${await js(position)}`);
    // The set, from the song's name.
    await go("Listen", "[data-session-touch=Play]");
    await tap("[data-touch=songs]");
    await until(`document.querySelectorAll("[data-touch-song]").length === 3`, 3000);
    await shot(`${app.name}-${label}-songs`);
    await tap(`[data-touch-song="Harbor Lights"]`);
    check(`${tag}: another song opens from the set`, (await until(`document.querySelector("[data-touch=songs]")?.textContent.includes("Harbor Lights") && !document.querySelector("[data-touch-song]")`, 5000)) === true);
    await tap("[data-touch=play]");
    // The position hides the transport, and is remembered; the mode has other pages.
    await tap("[data-touch=position]");
    check(`${tag}: the position hides the transport`, (await until(`!document.querySelector("[data-touch=play]")`, 3000)) === true);
    await tap("[data-touch=mode]");
    await until(`!!document.querySelector("[data-touch-sheet=Mode]")`, 3000);
    await wait(200);
    await shot(`${app.name}-${label}-mode`);
    const leads = await js(`[...document.querySelectorAll("[data-touch-menu]")].map((b) => b.dataset.touchMenu)`);
    check(`${tag}: under the mode button is what the foot hasn't`, same(leads, ["Songs", "Chart", "Lyrics", "Notes"]), leads.join(" · "));
    await tap("[data-touch-mode=Live]");
    const live = await until(`(() => { const t = [...document.querySelectorAll("[data-touch-tab]")].map((b) => b.dataset.touchTab); return t.includes("Chart") && t; })()`, 3000);
    check(`${tag}: Live has the pages for a stage`, same(live, ["Listen", "Songs", "Chart", "Lyrics", "Mix", "FX"]), (live || []).join(" · "));
    await go("Chart", "[data-session-touch=Chart] [data-home-chart]");
    await wait(400);
    await shot(`${app.name}-${label}-chart`);
    await go("Lyrics", "[data-session-touch=Lyrics] [data-home-lyrics]");
    await go("Listen", "[data-session-touch=Play] [data-touch-section]");
    await tap("[data-touch=mode]");
    await tap("[data-touch-mode=Mix]");
    await until(`!!document.querySelector("[data-touch-tab=TCP]")`, 3000);
    await tap("[data-touch=position]");
    check(`${tag}: and shows it again`, (await until(`!!document.querySelector("[data-touch=play]")`, 3000)) === true);
    await masteringWalk(app, tag, label, async () => {
      if (!(await js(`!!document.querySelector("[data-touch=mastering]")`))) await tap("[data-touch=more]");
      await until(`!!document.querySelector("[data-touch=mastering]")`, 3000);
      await tap("[data-touch=mastering]");
    });
  };

  try {
    for (const app of APPS.filter((app) => origins[app.name])) {
      const origin = origins[app.name];
      if (live) await deployed(app, origin);
      else if (app.name === "session") {
        const signedOut = await serve(join(dx, app.package, "release/web/public"), true);
        servers.push(signedOut);
        await page("Page.navigate", { url: `http://127.0.0.1:${signedOut.address().port}/home` });
        // Sessions stays mounted behind Home to retain its scroll position.
        const button = await until(`[...document.querySelectorAll('[data-sign-in] [data-home-press="sign-in"]:not(:disabled)')].find(el => el.checkVisibility({ visibilityProperty: true }))?.innerText`, 60000);
        check("session local: signed out, /home shows Sign in", button === "Sign in", button ?? "none");
        await shot("session-signed-out");
      } else if (app.rigFirst) {
        const signedOut = await serve(join(dx, app.package, "release/web/public"), true);
        servers.push(signedOut);
        for (const [label, width, height] of [["phone", 402, 874], ["desktop", 1440, 900]]) {
          await page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: width < 600 });
          await page("Page.navigate", { url: `http://127.0.0.1:${signedOut.address().port}/home` });
          await setsOverRig(`${app.name} ${label} local`);
          await shot(`${app.name}-${label}-signed-out`);
        }
      }
      const sizes = [["phone", 402, 874], ["desktop", 1440, 900]];
      if (app.touch) sizes.splice(1, 0, ["small", 360, 740], ["tablet", 834, 1194]);
      // SIZES=phone,tablet: only those, so that each can be a run of its own.
      const only = process.env.SIZES?.split(",");
      for (const [label, width, height] of sizes.filter(([label]) => !only || only.includes(label))) {
        const tag = `${app.name} ${label}`;
        const before = errors.length;
        await page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: width < 600 });
        // Session on a phone and a tablet is under a finger.
        await page("Emulation.setTouchEmulationEnabled", { enabled: !!app.touch && label !== "desktop", maxTouchPoints: 5 });
        const views = app.touch && label !== "desktop" ? app.touch : app.view;
        const t0 = Date.now();
        await page("Page.navigate", { url: `${origin}/home?fixture` });
        await until(`document.querySelector("[data-studio-web]") || document.querySelector("[data-opening-failed]")`, 60000);
        const failed = await js(`document.querySelector("[data-opening-failed]")?.textContent ?? ""`);
        check(`${tag}: opens`, !failed && !!(await js(`!!document.querySelector("[data-studio-web]")`)), failed || `${Date.now() - t0} ms`);

        if (app.alone) {
          await aloneWalk(app, tag, label, origin);
        } else if (app.rigFirst) {
          await rigWalk(app, tag, label, origin);
        } else {
        const thumb = views === app.touch;
        if (!thumb) {
        // Lands on the set's Overview: its songs, its own tabs, Open.
        const overview = await until(`document.body.innerText.includes("Sunday Morning") && !!document.querySelector("[data-home-press=open-view]") && document.body.innerText`, 20000);
        check(`${tag}: lands on the set's Overview with Open`, !!overview, overview ? overview.slice(0, 100).replace(/\s+/g, " ") : (await js(`document.body.innerText.slice(0, 160)`)).replace(/\s+/g, " "));
        const overviewTabs = await pill();
        check(`${tag}: the Overview's tabs are ${app.name}'s`, app.overview.every((tab) => overviewTabs.includes(tab)) && overviewTabs.every((tab) => [...app.overview, "More"].includes(tab)), overviewTabs.join(" · "));
        await wait(400);
        await shot(`${app.name}-${label}-overview`);



        // Open: into the app's view, one tab set, Back beside it.
        await press("[data-home-press=open-view]");
        }
        // A thumb's pages have a foot of their own, and Back at the top.
        const feet = thumb ? `[...document.querySelectorAll("[data-touch-foot] [data-touch-tab]")].map((b) => b.dataset.touchTab)` : `[...document.querySelectorAll("[data-home-pill] [data-home-tab]")].map((b) => b.dataset.homeTab).filter(Boolean)`;
        const leave = thumb ? "[data-touch=leave]" : "[data-home-press=back]";
        const viewTabs = await until(`(() => { const t = ${feet}; return t.includes(${JSON.stringify(views[0])}) && t; })()`, 10000);
        check(`${tag}: Open goes into ${views.join(" · ")}`, same(viewTabs, app.more ? [...views, "More"] : views), viewTabs ? viewTabs.join(" · ") : (await pill()).join(" · "));
        if (thumb) {
          const top = await js(`(() => { const r = document.querySelector("[data-touch=leave]").getBoundingClientRect(); return [r.x, r.y, !!document.querySelector("[data-home-foot]")]; })()`);
          check(`${tag}: Back is at the very top left, and the foot is the pages' alone`, top[0] >= 0 && top[0] <= 4 && top[1] >= 0 && top[1] <= 8 && !top[2], top.join(" "));
        } else {
          check(`${tag}: Back is beside the pill`, (await js(`!!document.querySelector("[data-home-press=back]")`)) === true);
        }

        if (thumb) await touchWalk(app, tag, label);
        else for (const tab of views) {
          await js(`[...document.querySelectorAll("[data-home-pill] [data-home-tab]")].find((b) => b.dataset.homeTab === ${JSON.stringify(tab)})?.click()`);
          const here = await until(`(document.querySelector("[data-home-pill] [data-home-on=page]")?.dataset.homeTab === ${JSON.stringify(tab)}) && (${app.shows(tab)})`, 30000);
          check(`${tag}: ${tab} shows its page`, here === true, here ? "" : `on ${await on()}`);
          // The view's first tab at both widths; the rest at the desktop's.
          if (tab === app.view[0] || label === "desktop") {
            if (app.name === "session") {
              await wait(800);
            } else {
              await wait(400);
            }
            await shot(`${app.name}-${label}-${tab.toLowerCase()}`);
            if (app.name === "session" && tab === "Mixer") {
              await effectWalk(app, tag);
              await undoWalk(tag);
              await masteringWalk(app, tag, label, () => press("[data-mastering=open]"));
            }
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

        const chosen = (tab) => thumb ? `document.querySelector("[data-touch-foot] [aria-current=page]")?.dataset.touchTab === ${JSON.stringify(tab)}` : `document.querySelector("[data-home-pill] [data-home-on=page]")?.dataset.homeTab === ${JSON.stringify(tab)}`;
        // Only these three consecutive phone tabs have distinct browser routes.
        const routes = thumb ? ["Arrange", "Mix", "FX"] : views;
        if (thumb) for (const tab of routes) {
          await press(`[data-touch-tab=${tab}]`);
          await until(chosen(tab), 10000);
          await wait(300);
        }
        await historyWalk(app, tag, chosen, routes);

        if (thumb) {
          await setWalk(app, tag, label, chosen, routes);
        } else {
        if (app.name === "session") {
          // The More sheet's Mixer opens the mixer and plays nothing; no entry of it is dead.
          // A thumb has the session's pages in their own foot.
          const more = async (entry) => {
            await press(leave);
            await until(`!!document.querySelector("[data-home-press=open-view]")`, 10000);
            await js(`document.querySelector("[data-home-pill] [data-home-tab=More]")?.click()`);
            const there = await until(`!!document.querySelector("[data-home-more-sheet]") && [...document.querySelectorAll("[data-home-more]")].map((b) => b.dataset.homeMore)`, 10000);
            await wait(300);
            await js(`document.querySelector(${JSON.stringify(`[data-home-more="${entry}"]`)})?.click()`);
            return there;
          };
          const entries = await more(thumb ? "Notes" : "Mixer");
          check(`${tag}: More has this app's pages only`, same(entries, thumb ? ["Notes"] : ["Session", "Mixer", "Lighting visualizer", "Notes"]), (entries || []).join(" · "));
          const [opens, on] = thumb ? ["Notes", `!!document.querySelector(".ln-notes")`] : ["Mixer", app.shows("Mixer")];
          const opened = await until(on, 20000);
          check(`${tag}: More's ${opens} opens`, opened === true && !(await js(`!!document.querySelector("[data-home-more-sheet]")`)));
        }

        // The notes are a page of the Launcher's, over the set.
        await press(app.name === "session" && thumb ? "[data-home-press=back]" : leave);
        const back = await until(`(() => { const t = [...document.querySelectorAll("[data-home-pill] [data-home-tab]")].map((b) => b.dataset.homeTab); return t.includes("Overview") && !!document.querySelector("[data-home-press=open-view]"); })()`, 10000);
        check(`${tag}: Back returns to the Overview`, back === true);
        // The top-level navigation: the sidebar (desktop) or the pill (phone) lists
        // this app's places and no other's, and a press keeps them.
        const places = () => js(`[...document.querySelectorAll(${JSON.stringify(width < 600 ? "[data-home-pill] [data-home-place]" : "[data-home-sidebar] [data-home-place]")})].map((b) => b.dataset.homePlace).filter(Boolean)`);
        const atPlace = async (place) => {
          await page("Page.navigate", { url: `${origin}/home?fixture&place=${place}` });
          return until(`(() => { const t = [...document.querySelectorAll(${JSON.stringify(width < 600 ? "[data-home-pill] [data-home-place]" : "[data-home-sidebar] [data-home-place]")})].map((b) => b.dataset.homePlace).filter(Boolean); return t.length && t; })()`, 60000);
        };
        const nav = await atPlace("Home");
        check(`${tag}: navigation is ${app.places.join(" · ")}`, same(nav, app.places), nav ? nav.join(" · ") : "none");
        await wait(500);
        await shot(`${app.name}-${label}-navigation`);
        await press(`[data-home-place=${app.own}]`);
        await until(`document.querySelector("[data-home-place=${app.own}]")?.getAttribute("aria-current") === "page"`, 10000);
        check(`${tag}: ${app.own} opens, the navigation stays ${app.name}'s`, same(await places(), app.places), (await places()).join(" · "));
        await wait(500);
        await shot(`${app.name}-${label}-navigation-${app.own.toLowerCase()}`);
        await press("[data-home-place=Setlists]");
        await until(`document.querySelector("[data-home-place=Setlists]")?.getAttribute("aria-current") === "page"`, 10000);
        check(`${tag}: Setlists opens, the navigation stays ${app.name}'s`, same(await places(), app.places), (await places()).join(" · "));
        // A link to another app's page: Home, this app's navigation, and a note saying where it lives.
        await page("Page.navigate", { url: `${origin}${app.foreign}?fixture` });
        const lands = await until(`(() => { const t = [...document.querySelectorAll(${JSON.stringify(width < 600 ? "[data-home-pill] [data-home-place]" : "[data-home-sidebar] [data-home-place]")})].map((b) => b.dataset.homePlace).filter(Boolean); return t.length && { t, on: document.querySelector("[data-home-place][aria-current=page]")?.dataset.homePlace, note: document.querySelector("[data-note]")?.textContent ?? "" }; })()`, 60000);
        check(`${tag}: ${app.foreign} (another app's) opens Home and says where it lives`, !!lands && same(lands.t, app.places) && lands.on === "Home" && / is in /.test(lands.note), lands ? `${lands.on}; ${lands.note}` : "no page");
        await shot(`${app.name}-${label}-navigation-foreign-link`);
        }
        }
        // Missing by design: config.json (none: the made-up library) and the
        // venue's areas.json (read as optional). Listed, not failed.
        const expected = (line) => /404/.test(line) && /\/config\.json|\/areas\.json/.test(line);
        const said = errors.slice(before).filter((line) => !expected(line));
        const known = errors.slice(before).filter(expected);
        if (known.length) console.log(`     ${tag}: expected 404s: ${known.map((line) => line.split(" ").pop()).join(", ")}`);
        check(`${tag}: no console errors`, said.length === 0, said.slice(0, 5).join(" | "));
      }
      // Deep links: the app's routes open where they say, on the same bundle.
      await page("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
      const beforeLinks = errors.length;
      await page("Page.navigate", { url: `${origin}/setlists/Sunday%20Morning?fixture` });
      const deep = app.alone
        ? await until(`${app.shows(app.view[0])} && document.querySelectorAll("[data-tab]").length > 1 && document.querySelector("[data-ignition-window]").innerText.includes("Sunday Morning")`, 60000)
        : await until(`document.body.innerText.includes("Sunday Morning") && !!document.querySelector("[data-home-press=open-view]")`, 60000);
      check(`${app.name}: /setlists/<name> opens that setlist${app.alone ? "'s live page" : "'s Overview"}`, !!deep, deep ? "" : (await js(`document.body.innerText.slice(0, 120)`)).replace(/\s+/g, " "));
      await shot(`${app.name}-desktop-deeplink`);
      await page("Page.navigate", { url: `${origin}/home?fixture` });
      const homeOpened = await until(`!!document.querySelector("[data-studio-web]")`, 60000);
      check(`${app.name}: /home opens the app`, !!homeOpened);
      const linkErrors = errors.slice(beforeLinks).filter((line) => !(/404/.test(line) && /\/config\.json|\/areas\.json/.test(line)));
      check(`${app.name}: no console errors on the deep links`, linkErrors.length === 0, linkErrors.slice(0, 3).join(" | "));
    }
  } finally {
    if (process.env.APPS_REQUESTS) await writeFile(process.env.APPS_REQUESTS, requests.join("\n") + "\n");
    await close();
    for (const server of servers) server.close();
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
