// The apps' landing pages in headless Chrome (docs/web/landing.md), on one
// origin with the app, as keyflow.fasttrackstudio.app is: `/` the page of
// web/site, `/editor` and every other path the app.
//
//  - Session's, Signal's and Ignition's: static too, every picture there, Open to
//    /home, and an old address with a word the app reads goes on there;
//  - Keyflow's `/` is the landing, signed in or not, at a phone's and a desktop's width:
//    static (nothing of the app or its wasm is asked for), nothing wider than
//    the page, the window's height never moving while the chart types itself,
//    still under prefers-reduced-motion;
//  - only an old `/` address the app reads goes on to it, its query and
//    fragment kept; `/home` opens the app too, named /editor;
//  - Open opens the app; a chart made there is there after `/` and Open; a
//    reload stays in the app; a sign-in ends in it;
//  - a browser that kept the app at `/` (the service worker from before the
//    landing) gets the landing there, and the app with no network at /editor.
//
//   node tests/web/landing-check.mjs <Keyflow's public dir> [shots dir]
//   PARTS=page,family,app,sign-in,worker: only these.

import { execFileSync } from "node:child_process";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { extname, join } from "node:path";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
import { browser, check, results, serve } from "./hub-check.mjs";

const here = fileURLToPath(new URL(".", import.meta.url));
const root = process.argv[2];
const shots = process.argv[3] ?? join(tmpdir(), "landing-shots");
if (!root) {
  console.error("usage: node tests/web/landing-check.mjs <Keyflow's public dir> [shots dir]");
  process.exit(2);
}
const wait = (ms) => new Promise((ok) => setTimeout(ok, ms));
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".json": "application/json", ".svg": "image/svg+xml", ".woff2": "font/woff2", ".jpg": "image/jpeg", ".png": "image/png", ".webp": "image/webp" };

// The site on an origin of its own: a Drive nobody is signed in to, whose
// issuer signs anyone in at once. `old`: as it was before the landing page.
async function site(landing) {
  const state = { old: false, asked: [] };
  const json = (res, headers, body) => (res.writeHead(200, { ...headers, "content-type": "application/json" }).end(JSON.stringify(body)), true);
  const file = async (res, headers, path) => {
    const body = await readFile(path).catch(() => null);
    body ? res.writeHead(200, { ...headers, "content-type": types[extname(path)] }).end(body) : res.writeHead(404, headers).end();
  };
  const server = await serve(root, (req, res, url, headers) => {
    state.asked.push(url.pathname);
    if (state.old && url.pathname === "/service-worker.js") return void file(res, headers, join(here, "fixtures/keyflow-worker-before-landing.js")), true;
    if (!state.old && url.pathname === "/") return void file(res, headers, join(landing, "index.html")), true;
    if (!state.old && url.pathname.startsWith("/_site/")) return void file(res, headers, join(landing, url.pathname)), true;
    if (url.pathname === "/config.json") return json(res, headers, { drive: "/api", callback: "/auth/callback" });
    if (url.pathname === "/api/orgs") return json(res, headers, { signed_in: false, auth: { issuer: `http://${req.headers.host}/issuer`, client_id: "fixture" } });
    if (url.pathname === "/issuer/oauth2/token") return json(res, headers, { access_token: "made-up", token_type: "Bearer", expires_in: 3600 });
    if (url.pathname.startsWith("/issuer/")) return res.writeHead(302, { ...headers, location: `/auth/callback?code=made-up&state=${encodeURIComponent(url.searchParams.get("state"))}` }).end(), true;
    if (url.pathname.startsWith("/api/")) return res.writeHead(404, headers).end(), true;
    return false;
  });
  const sockets = new Set();
  server.on("connection", (socket) => { sockets.add(socket); socket.on("close", () => sockets.delete(socket)); });
  const close = () => new Promise((done) => { server.close(done); for (const socket of sockets) socket.destroy(); });
  return { origin: `http://127.0.0.1:${server.address().port}`, state, close };
}

async function visitor({ width, height, mobile = false }) {
  const { page, errors, close } = await browser();
  const evaluate = async (expression) => (await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result.value;
  const until = async (expression, ms = 30000) => {
    for (const end = Date.now() + ms; Date.now() < end; await wait(60)) if (await evaluate(`!!(${expression})`)) return true;
    return false;
  };
  const go = async (url, ready) => {
    await evaluate("window.__left = true");
    await page("Page.navigate", { url });
    return until(`!window.__left && document.readyState === "complete" && (${ready})`, 40000);
  };
  const click = async (selector) => {
    const at = await evaluate(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); e?.scrollIntoView({ block: "nearest" }); const r = e?.getBoundingClientRect(); return r ? { x: r.x + r.width / 2, y: r.y + r.height / 2 } : null; })()`);
    if (!at) return false;
    for (const type of ["mousePressed", "mouseReleased"]) await page("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: 1 });
    return true;
  };
  const shot = async (name) => writeFile(join(shots, `${name}.png`), Buffer.from((await page("Page.captureScreenshot", { format: "png" })).data, "base64"));
  await page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile });
  return { page, errors, close, evaluate, until, go, click, shot };
}

const LANDING = `document.querySelector("[data-open]")`;
const APP = `document.querySelector("[data-keyflow-window]")`;
const place = "location.pathname + location.search + location.hash";
const desktop = { width: 1440, height: 900 };

async function page(landing, name, size) {
  const { origin, state, close } = await site(landing);
  const ann = await visitor(size);
  const at = (what) => `${name}: ${what}`;
  try {
    check(at("/ is the landing"), (await ann.go(origin, LANDING)) && (await ann.evaluate(`document.querySelectorAll("h1").length`)) === 1);
    check(at("its first chart is on it before anything is fetched"), (await ann.evaluate(`document.querySelector("[data-sheet]").children.length`)) > 50);
    await ann.evaluate("document.fonts.ready.then(() => 1)");
    await ann.shot(`landing-${name}`);
    check(at("nothing is wider than the page"), await ann.evaluate("document.documentElement.scrollWidth <= innerWidth"));
    const tall = `document.querySelector(".kf-window").offsetHeight + "/" + document.documentElement.scrollHeight`;
    const was = await ann.evaluate(tall), whole = await ann.evaluate(`document.querySelector("[data-source]").textContent`);
    const moved = new Set(), names = new Set();
    for (const end = Date.now() + 14000; Date.now() < end; await wait(100)) {
      moved.add(await ann.evaluate(tall));
      names.add(await ann.evaluate(`document.querySelector("[data-name]").textContent`));
    }
    check(at("the chart is taken away and the next one typed"), names.has("Midnight_Dreams.kf") && names.has("Autumn_Leaves.kf") && (await ann.evaluate(`document.querySelector("[data-source]").textContent`)) !== whole, [...names].slice(-3).join(" "));
    check(at("the page doesn't move while it does"), moved.size === 1 && moved.has(was), [...moved].join(" "));
    await ann.shot(`landing-${name}-typing`);
    check(at("nothing of the app is asked for"), !state.asked.some((path) => /^\/(assets|wasm|engine|api|config|service-worker)|wasm/.test(path)), [...new Set(state.asked)].join(" "));
    check(at("signed in it is the landing too"), (await ann.evaluate(`localStorage.setItem("drive:auth", '{"access_token":"made-up"}'), document.cookie = "drive_token=made-up", 1`)) && (await ann.go(origin, LANDING)) && (await ann.evaluate(place)) === "/");
    check(at("and with a query the app doesn't read"), (await ann.go(`${origin}/?utm_source=x#top`, LANDING)) && (await ann.evaluate(place)) === "/?utm_source=x#top");
    await ann.page("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
    state.asked.length = 0;
    await ann.go(origin, LANDING);
    await wait(4500);
    check(at("with less motion asked for it stands still"), (await ann.evaluate(`document.querySelector("[data-source]").textContent`)) === whole && !state.asked.includes("/_site/frames.json"));
    check(at("the console has no errors"), ann.errors.length === 0, ann.errors.slice(0, 3).join(" | "));
  } finally {
    await ann.close();
    await close();
  }
}

// Session's, Signal's and Ignition's page: the app itself isn't here, only what is asked for.
async function family(landing, id) {
  const { origin, state, close } = await site(landing);
  const ann = await visitor(desktop);
  const at = (what) => `${id}: ${what}`;
  const ready = `document.querySelector(".hero .button")`;
  try {
    for (const [name, size] of [["desktop", desktop], ["phone", { width: 390, height: 844, mobile: true }]]) {
      await ann.page("Emulation.setDeviceMetricsOverride", { ...size, mobile: !!size.mobile, deviceScaleFactor: 1 });
      check(at(`/ is its landing, on a ${name}`), (await ann.go(origin, ready)) && (await ann.evaluate(`document.title.toLowerCase().startsWith(${JSON.stringify(id)})`)));
      check(at("nothing is wider than the page, and every picture is there"), await ann.evaluate(`Promise.all([...document.images].map((i) => { i.loading = "eager"; return i.decode().then(() => true, () => false); })).then((all) => all.every(Boolean) && document.documentElement.scrollWidth <= innerWidth)`));
      await ann.shot(`landing-${id}-${name}`);
    }
    check(at("Open goes to /home"), (await ann.evaluate(`${ready}.href`)) === `https://${id}.fasttrackstudio.app/home`);
    check(at("nothing of the app is asked for"), state.asked.every((path) => path === "/" || path.startsWith("/_site/")), [...new Set(state.asked)].join(" "));
    check(at("the console has no errors"), ann.errors.length === 0, ann.errors.slice(0, 3).join(" | "));
    await ann.go(`${origin}/?setlist=Sunday%20Morning&tab=lyrics#x`, `location.pathname !== "/"`);
    check(at("an old address goes on to the app, whole"), state.asked.includes("/home"));
  } finally {
    await ann.close();
    await close();
  }
}

async function app(landing) {
  const { origin, close } = await site(landing);
  const ann = await visitor(desktop);
  const at = (what) => `the app: ${what}`;
  const listed = `document.querySelector('[data-library-chart="Made Here"]')`;
  const goHome = async () => { await ann.click('[data-tab="Home"]'); return ann.until(`document.querySelector("[data-home]")`, 8000); };
  try {
    check(at("an old / address it reads goes on to it, whole"), (await ann.go(`${origin}/?fixture#x`, APP)) && (await ann.evaluate(place)) === "/editor?fixture#x", await ann.evaluate(place));
    check(at("/home opens it, at /editor"), (await ann.go(`${origin}/home`, APP)) && (await ann.evaluate(place)) === "/editor", await ann.evaluate(place));
    const manifest = JSON.parse(await ann.evaluate(`fetch(document.querySelector("link[rel=manifest]").href).then((a) => a.text())`));
    check(at("installed it starts at /editor, with icons"), manifest.start_url === "/editor" && (await ann.evaluate(`Promise.all(${JSON.stringify(manifest.icons)}.map((i) => createImageBitmap ? fetch(i.src).then((a) => a.blob()).then(createImageBitmap).then((b) => b.width + "x" + b.height === i.sizes) : 0)).then((all) => all.every(Boolean))`)));
    await ann.go(origin, LANDING);
    await ann.click("[data-open]");
    check(at("Open opens it"), (await ann.until(APP, 40000)) && (await ann.evaluate(place)) === "/editor", await ann.evaluate(place));
    check(at("on an empty chart"), await ann.until(`document.querySelector("[data-untitled]")`, 20000));
    await wait(1000);
    await goHome();
    await ann.until(`[...document.querySelectorAll("button")].some((b) => b.innerText.trim() === "New chart")`, 8000);
    await ann.evaluate(`[...document.querySelectorAll("button")].find((b) => b.innerText.trim() === "New chart").dataset.checked = "new"`);
    await ann.click("[data-checked=new]");
    await ann.until(`document.querySelector("[data-untitled]")`, 20000);
    await ann.click('[data-opening="title"]');
    await ann.until(`document.activeElement === document.querySelector("[data-name-input]")`, 8000);
    await ann.page("Input.insertText", { text: "Made Here" });
    await ann.click("[data-name-make]");
    check(at("a chart is made and kept"), await ann.until(`document.querySelector('[data-anchor][data-kind="bar"]') && document.querySelector('[data-save="saved"]')`, 20000));
    await ann.evaluate("window.__left = true");
    await ann.page("Page.reload", {});
    check(at("a reload stays in it"), (await ann.until(`!window.__left && ${APP}`, 40000)) && (await ann.evaluate(place)) === "/editor" && (await ann.until(`document.querySelector('[data-anchor][data-kind="bar"]')`, 15000)));
    check(at("/ is still the landing"), await ann.go(origin, LANDING));
    await ann.click("[data-open]");
    await ann.until(APP, 40000);
    await wait(1000);
    await goHome();
    check(at("and after Open the chart is there"), await ann.until(listed, 10000));
    check(at("the console has no errors"), ann.errors.length === 0, ann.errors.slice(0, 3).join(" | "));
  } finally {
    await ann.close();
    await close();
  }
}

async function signIn(landing) {
  const { origin, state, close } = await site(landing);
  const ann = await visitor(desktop);
  try {
    await ann.go(origin, LANDING);
    await ann.click("[data-open]");
    await ann.until(APP, 40000);
    const button = `[...document.querySelectorAll("button")].find((b) => b.innerText.trim() === "Sign in" && b.getBoundingClientRect().width)`;
    await ann.click('[data-tab="Home"]');
    check("signing in: the app offers it", await ann.until(button, 10000));
    await ann.evaluate(`window.__left = true, ${button}.click()`);
    check("signing in ends in the app", (await ann.until(`!window.__left && location.pathname !== "/auth/callback" && ${APP}`, 40000)) && state.asked.includes("/issuer/oauth2/token") && (await ann.evaluate(place)) === "/editor", await ann.evaluate(place));
  } finally {
    await ann.close();
    await close();
  }
}

// The browser had Keyflow before the landing page: the app, kept for `/`.
async function worker(landing) {
  const { origin, state, close } = await site(landing);
  const ann = await visitor(desktop);
  const at = (what) => `a kept app: ${what}`;
  const kept = (path, words) => `(async () => { const page = await (await caches.open("keyflow-page")).match(${JSON.stringify(path)}); return !!page && (await page.text()).includes(${JSON.stringify(words)}); })()`;
  const eventually = async (expression) => {
    for (const end = Date.now() + 40000; Date.now() < end; await wait(200)) if (await ann.evaluate(expression)) return true;
    return false;
  };
  const wasm = `(async () => (await (await caches.open("keyflow-page")).keys()).some((r) => r.url.endsWith(".wasm")))()`;
  let open = true;
  try {
    state.old = true;
    await ann.go(origin, APP);
    check(at("the old worker keeps the app for /"), (await eventually(wasm)) && (await eventually(kept("/", 'id="arriving"'))));
    state.old = false;
    check(at("/ is the landing all the same"), await ann.go(origin, LANDING));
    check(at("the app is kept for /editor, and not for /"), (await eventually(kept("/editor", 'id="arriving"'))) && !(await ann.evaluate(kept("/", 'id="arriving"'))));
    await ann.go(origin, LANDING);
    check(at("the landing is kept for /"), await eventually(kept("/", "data-open")));
    await close();
    open = false;
    check(at("with no network / is the landing"), await ann.go(origin, LANDING));
    check(at("and /editor the app"), await ann.go(`${origin}/editor`, APP));
    check(at("and /home"), (await ann.go(`${origin}/home`, APP)) && (await ann.evaluate(place)) === "/editor");
  } finally {
    await ann.close();
    if (open) await close();
  }
}

await mkdir(shots, { recursive: true });
const built = await mkdtemp(join(tmpdir(), "landing-"));
try {
  execFileSync("bun", ["src/build.ts", built], { cwd: join(here, "../../web/site"), stdio: "inherit" });
  const landing = join(built, "keyflow");
  const parts = process.env.PARTS?.split(",");
  const all = { family: ["session", "signal", "ignition"].map((id) => () => family(join(built, id), id)), page: [() => page(landing, "desktop", desktop), () => page(landing, "phone", { width: 390, height: 844, mobile: true })], app: [() => app(landing)], "sign-in": [() => signIn(landing)], worker: [() => worker(landing)] };
  // Each in a browser and on a site of its own, side by side.
  await Promise.all(Object.entries(all).filter(([name]) => !parts || parts.includes(name)).flatMap(([name, runs]) => runs.map((run) => run().catch((why) => check(`${name}: it went through`, false, String(why?.stack ?? why).split("\n").slice(0, 3).join(" | "))))));
} finally {
  await rm(built, { recursive: true, force: true });
}
const failed = results.filter((result) => !result.passed).length;
console.log(`${results.length - failed}/${results.length} passed; shots in ${shots}`);
process.exit(failed ? 1 : 0);
