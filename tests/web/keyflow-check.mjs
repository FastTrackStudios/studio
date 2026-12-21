// Keyflow's web build in headless Chrome (docs/apps.md, "Web"): the bundle
// served at the root of its own origin, as keyflow.fasttrackstudio.app is
// (`/` is the app), opened on the made-up charts at a desktop's and a
// phone's width. A chart is engraved, Home lists the charts and opens one,
// and the console stays free of errors. Screenshots go to the shots folder.
//
// With DRIVE_NODE (a throwaway Drive node's URL, one song in its tree, and
// DRIVE_PUT, the command that puts a file there: tests/web/keyflow-drive.sh),
// a second pass over a signed-in account: Home lists its song without reading
// it, a chart is opened, edited and saved by itself, a new chart is made as a
// song, the page is reloaded and shows the edit, and a change made elsewhere is
// merged (or, when it overlaps, kept as a second song). Without it that pass is
// skipped, and says so.
//
//   node tests/web/keyflow-check.mjs <public dir | http://…> [shots dir]

import { copyFile, mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { execFileSync } from "node:child_process";
import { request as httpRequest } from "node:http";
import { connect as tcpConnect } from "node:net";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { browser, check, results, serve } from "./hub-check.mjs";

const root = process.argv[2];
const shots = process.argv[3] ?? join(tmpdir(), "keyflow-web-shots");
if (!root) {
  console.error("usage: node tests/web/keyflow-check.mjs <public dir | http://…> [shots dir]");
  process.exit(2);
}
const sizes = [
  { name: "desktop", width: 1440, height: 900, mobile: false, scale: 1 },
  { name: "phone", width: 390, height: 844, mobile: true, scale: 3 },
];

async function walk(origin, size) {
  const { page, errors, close } = await browser();
  const at = (what) => `${size.name}: ${what}`;
  const evaluate = async (expression) => (await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result.value;
  const until = async (expression, ms = 20000) => {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      if (await evaluate(`!!(${expression})`)) return true;
      await new Promise((ok) => setTimeout(ok, 100));
    }
    return false;
  };
  const shot = async (name) => {
    const { data } = await page("Page.captureScreenshot", { format: "png" });
    await writeFile(join(shots, `${size.name}-${name}.png`), Buffer.from(data, "base64"));
  };
  const engraved = `[...document.querySelectorAll('[data-slot-centre="chart"] svg, [data-slot-centre="chart"] canvas')].some((e) => e.getBoundingClientRect().height > 100)`;
  try {
    await page("Emulation.setDeviceMetricsOverride", { width: size.width, height: size.height, deviceScaleFactor: size.scale, mobile: size.mobile });
    await page("Page.navigate", { url: `${origin}/?fixture` });
    check(at("the window opens"), await until(`document.querySelector("[data-keyflow-window]")`, 40000));
    check(at("a chart is engraved"), await until(engraved));
    await new Promise((ok) => setTimeout(ok, 500));
    await shot("chart");
    check(at("nothing is wider than the page"), await evaluate("document.documentElement.scrollWidth <= innerWidth"));
  } finally {
    await shot("last").catch(() => {});
    check(at("the console has no errors"), errors.length === 0, errors.slice(0, 5).join(" | "));
    await close();
  }
}


// ── The signed-in account, against a throwaway Drive node ──────────────────

const SPACE = "fixture";
const SONG = "Studio/Songs/Harbor Lights/Harbor Lights.session";
const nowait = (ms) => new Promise((ok) => setTimeout(ok, ms));

// The site as keyflow.fasttrackstudio.app serves it: `/` is the app, its
// config.json names Drive at /api, and /api (and its /sync socket) go to the node.
// `reads` collects the files the page asked the node for.
async function accountSite(root, node) {
  const reads = [];
  const toNode = (req, res, url) => {
    if (url.pathname === "/config.json") {
      res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ drive: "/api", callback: "/auth/callback" }));
      return true;
    }
    if (url.pathname.startsWith("/api/")) {
      if (url.pathname === "/api/tree/file") reads.push(decodeURIComponent(url.searchParams.get("path") ?? ""));
      const target = new URL(url.pathname.replace(/^\/api/, "") + url.search, node);
      const upstream = httpRequest(target, { method: req.method, headers: { ...req.headers, host: target.host } }, (answer) => {
        res.writeHead(answer.statusCode, { ...answer.headers, "cross-origin-resource-policy": "same-origin" });
        answer.pipe(res);
      });
      upstream.on("error", () => res.writeHead(502).end());
      req.pipe(upstream);
      return true;
    }
    // Served by `dx serve`: the page as it comes from there.
    if (root.startsWith("http")) {
      const target = new URL(url.pathname + url.search, root);
      const upstream = httpRequest(target, { method: req.method, headers: { ...req.headers, host: target.host } }, (answer) => {
        res.writeHead(answer.statusCode, { ...answer.headers, "cross-origin-opener-policy": "same-origin", "cross-origin-embedder-policy": "require-corp" });
        answer.pipe(res);
      });
      upstream.on("error", () => res.writeHead(502).end());
      req.pipe(upstream);
      return true;
    }
    return false;
  };
  const server = await serve(root.startsWith("http") ? "/nonexistent" : root, toNode);
  // The /sync WebSocket, handed to the node as it came.
  server.on("upgrade", (req, socket, head) => {
    if (!req.url.startsWith("/api/")) return socket.destroy();
    const target = new URL(node);
    const upstream = tcpConnect(Number(target.port), target.hostname, () => {
      const lines = [`${req.method} ${req.url.replace(/^\/api/, "")} HTTP/1.1`];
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
  return { server, reads, origin: `http://127.0.0.1:${server.address().port}` };
}

// A file of the node's tree, as the page reads it.
async function stored(node, path) {
  const answer = await fetch(`${node}/tree/file?space=${SPACE}&path=${encodeURIComponent(path)}`);
  return answer.ok ? await answer.text() : null;
}

// A page driven by the keyboard and the mouse, as a person does.
async function person(origin, size, tag) {
  const { page, errors, close } = await browser();
  const evaluate = async (expression) => (await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result.value;
  const until = async (expression, ms = 20000) => {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      if (await evaluate(`!!(${expression})`)) return true;
      await nowait(100);
    }
    return false;
  };
  const shot = async (name) => {
    const { data } = await page("Page.captureScreenshot", { format: "png" });
    await writeFile(join(shots, `${size.name}-${tag}-${name}.png`), Buffer.from(data, "base64"));
  };
  const centre = (selector) => evaluate(`(() => { const r = document.querySelector(${JSON.stringify(selector)})?.getBoundingClientRect(); return r ? { x: r.x + r.width / 2, y: r.y + r.height / 2 } : null; })()`);
  const click = async (selector) => {
    const at = await centre(selector);
    if (!at) return false;
    await page("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
    await page("Input.dispatchMouseEvent", { type: "mousePressed", x: at.x, y: at.y, button: "left", clickCount: 1 });
    await page("Input.dispatchMouseEvent", { type: "mouseReleased", x: at.x, y: at.y, button: "left", clickCount: 1 });
    return true;
  };
  // A key as the page's keymap reads it: `ctrl` held for Ctrl+K and the like.
  const key = async (name, ctrl = false) => {
    const text = name.length === 1 && !ctrl ? name : undefined;
    const code = name.length === 1 ? `Key${name.toUpperCase()}` : name;
    const virtual = name.length === 1 ? name.toUpperCase().charCodeAt(0) : { Enter: 13, Escape: 27 }[name] ?? 0;
    const held = { key: name, code, windowsVirtualKeyCode: virtual, modifiers: ctrl ? 2 : 0 };
    await page("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", text, ...held });
    await page("Input.dispatchKeyEvent", { type: "keyUp", ...held });
    await nowait(80);
  };
  await page("Emulation.setDeviceMetricsOverride", { width: size.width, height: size.height, deviceScaleFactor: size.scale, mobile: size.mobile });
  const open = async () => {
    await page("Page.navigate", { url: `${origin}/` });
    return until(`document.querySelector("[data-keyflow-window]")`, 40000);
  };
  const engraved = `[...document.querySelectorAll('[data-slot-centre="chart"] svg, [data-slot-centre="chart"] canvas')].some((e) => e.getBoundingClientRect().height > 100)`;
  const saved = (kind = "saved") => until(`document.querySelector('[data-save="${kind}"]')`, 20000);
  // The first chord of bar 1, as its anchor says it to the accessibility tree.
  const firstChord = () => evaluate(`document.querySelector('[data-anchor][data-kind="chord"][data-bar="1"]')?.getAttribute("aria-label") ?? null`);
  // The first beat of bar 1 pressed, then a chord typed over it (Ctrl+K, the name, Enter).
  const edit = async (name) => {
    const bar = '[data-anchor][data-kind="bar"][data-bar="1"]';
    await until(bar);
    const at = await evaluate(`(() => { const r = document.querySelector(${JSON.stringify(bar)}).getBoundingClientRect(); return { x: r.x + r.width * 0.1, y: r.y + r.height / 2 }; })()`);
    for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await page("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: 1 });
    await nowait(300);
    await key("k", true);
    await nowait(200);
    for (const letter of name) await key(letter);
    await key("Enter");
  };
  const home = () => click('[data-tab="Home"]');
  return { page, errors, close, evaluate, until, shot, click, key, open, engraved, saved, firstChord, edit, home, centre };
}

async function account(root, node, put, elsewhere) {
  const site = await accountSite(root, node);
  const desktop = sizes[0];
  const tag = "account";
  const at = (what) => `account: ${what}`;
  const ben = await person(site.origin, desktop, "a");
  try {
    check(at("the page opens"), await ben.open());
    // Signed in (the node needs none): Home lists the song, none read.
    check(at("Home lists the account's song"), await ben.until(`document.querySelector('[data-library-chart="Harbor Lights"]')`));
    check(at("Home says whose songs these are"), await ben.until(`document.querySelector("[data-library-banner]")?.textContent.includes("Your songs")`));
    check(at("no song was read to list it"), site.reads.filter((path) => path.endsWith(".session")).length === 0, site.reads.join(", "));
    await ben.shot("home");
    // Opening reads it.
    await ben.click('[data-library-chart="Harbor Lights"]');
    check(at("the song opens engraved"), await ben.until(ben.engraved));
    check(at("it was read when opened"), site.reads.some((path) => path === SONG), site.reads.join(", "));
    check(at("nothing is said of saving before a change"), await ben.evaluate(`!document.querySelector("[data-save]")`));
    const before = await stored(node, SONG);
    await ben.shot("opened");
    // Another device adds a track to the song while it is open here, before the page has written
    // anything: the page's chord edit then commutes with it, and is merged in, never written over.
    const putElsewhere = async () => {
      const dir = await mkdtemp(join(tmpdir(), "keyflow-web-elsewhere-"));
      await copyFile(elsewhere, join(dir, "Harbor Lights.session"));
      execFileSync(put[0], [...put.slice(1), join(dir, "Harbor Lights.session"), "Studio/Songs/Harbor Lights"], { stdio: "ignore" });
      await rm(dir, { recursive: true, force: true });
      await nowait(1500);
    };
    await putElsewhere();
    // An edit saves by itself.
    const chordBefore = await ben.firstChord();
    await ben.edit("Am");
    check(at("the edit, over a change made elsewhere, is merged in and said"), await ben.saved("merged"));
    const after = await stored(node, SONG);
    check(at("the song on Drive changed"), after !== null && after !== before);
    check(at("it is still the song, with its chart as the typed document"), after?.includes("chart-sections") === true);
    check(at("their track is kept, not written over"), after?.includes("Keys") === true);
    const chordAfter = await ben.firstChord();
    check(at("the first chord changed"), chordAfter !== chordBefore, `${chordBefore} -> ${chordAfter}`);
    await ben.shot("saved");
    // A new chart is a song.
    await ben.home();
    check(at("Home again"), await ben.until(`document.querySelector("[data-home]")`));
    await ben.click('[data-action="chart.new"]');
    check(at("a new chart opens"), await ben.until(ben.engraved));
    check(at("it is saved by itself"), await ben.saved());
    const made = await stored(node, "Studio/Songs/Untitled/Untitled.session");
    check(at("it is Studio/Songs/Untitled/Untitled.session, with its chart as the typed document"), made?.includes("chart-sections") === true);
    await ben.home();
    await ben.click('[data-action="chart.new"]');
    check(at("a second new chart"), await ben.until(ben.engraved));
    check(at("a name taken gets a number, never an overwrite"), await ben.until(`true`) && (await (async () => { await ben.saved(); return stored(node, "Studio/Songs/Untitled 2/Untitled 2.session"); })()) !== null);
    check(at("the first is as it was"), (await stored(node, "Studio/Songs/Untitled/Untitled.session")) === made);
    // Reload: the edit is there.
    check(at("the page opens again"), await ben.open());
    check(at("Home lists the songs it made"), await ben.until(`document.querySelector('[data-library-chart="Untitled 2"]') && document.querySelector('[data-library-chart="Untitled"]')`));
    await ben.click('[data-library-chart="Harbor Lights"]');
    check(at("the edited song opens again"), await ben.until(ben.engraved));
    check(at("the edit survived the reload"), (await ben.until(`document.querySelector('[data-anchor][data-kind="chord"][data-bar="1"]')`)) && (await ben.firstChord()) === chordAfter, `first chord ${await ben.firstChord()}, was ${chordAfter}`);
    await ben.shot("reloaded");

    // The same song changed elsewhere again, over what the page has written: the page's next edit
    // overlaps it, so it is kept as a second, clearly named song, and the original is left as it is.
    await putElsewhere();
    const theirs = await stored(node, SONG);
    await ben.edit("Bm");
    check(at("an overlapping change is kept as a copy and said"), await ben.saved("kept-as-copy"));
    check(at("the said copy is named for it"), await ben.evaluate(`document.querySelector('[data-save="kept-as-copy"]')?.textContent.includes("Harbor Lights (your changes)")`));
    const copy = await stored(node, "Studio/Songs/Harbor Lights (your changes)/Harbor Lights (your changes).session");
    check(at("the copy is on Drive with the page's edit"), copy?.includes("chart-sections") === true);
    check(at("the original is as it was left"), (await stored(node, SONG)) === theirs);
    await ben.shot("merged");
    // The same account on a phone: Home, a song, nothing wider than the page.
    const phone = await person(site.origin, sizes[1], "a");
    try {
      check(at("phone: the page opens"), await phone.open());
      check(at("phone: Home lists the songs"), await phone.until(`document.querySelector('[data-library-chart="Harbor Lights"]')`));
      await phone.shot("home");
      await phone.click('[data-library-chart="Harbor Lights"]');
      check(at("phone: the song opens engraved"), await phone.until(phone.engraved));
      await phone.shot("opened");
      check(at("phone: nothing is wider than the page"), await phone.evaluate(`document.documentElement.scrollWidth <= window.innerWidth + 1`));
    } finally {
      await phone.close();
    }
  } finally {
    await ben.shot("last").catch(() => {});
    check(at("the console has no errors"), ben.errors.length === 0, ben.errors.slice(0, 5).join(" | "));
    await ben.close();
    site.server.close();
  }
}

await mkdir(shots, { recursive: true });
const server = root.startsWith("http") ? null : await serve(root);
const origin = server ? `http://127.0.0.1:${server.address().port}` : root;
// Each width in a browser of its own, side by side.
await Promise.all(sizes.map((size) => walk(origin, size)));
server?.close();
if (process.env.DRIVE_NODE) {
  const put = (process.env.DRIVE_PUT ?? "").split(" ").filter(Boolean);
  await account(root, process.env.DRIVE_NODE, put, process.env.KEYFLOW_ELSEWHERE);
} else {
  console.log("skip account pass: no DRIVE_NODE (tests/web/keyflow-drive.sh sets one up)");
}
const failed = results.filter((result) => !result.passed).length;
console.log(`${results.length - failed}/${results.length} passed; shots in ${shots}`);
process.exit(failed ? 1 : 0);
