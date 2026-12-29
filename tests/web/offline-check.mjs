// The apps' page with no network (apps/studio-web/web/service-worker.js), in
// headless Chrome: a made-up site of a page and its parts, served as the
// deploy serves an app's, visited, and then not served any more. No bundle is
// needed: the worker is the real one, the page is not.
//
//   node tests/web/offline-check.mjs

import { mkdtemp, readFile, rm } from "node:fs/promises";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
import { browser, check, results, serve } from "./hub-check.mjs";

const worker = await readFile(fileURLToPath(new URL("../../apps/studio-web/web/service-worker.js", import.meta.url)));
const wait = (ms) => new Promise((ok) => setTimeout(ok, ms));
const state = { version: 1, asked: [] };
// A part that comes in two halves, the second once it's let go.
const half = {};
half.free = new Promise((done) => (half.letGo = done));

// As `browser::keep_page` registers it.
const page = () => `<!doctype html><title>app ${state.version}</title><script src="/assets/app-${state.version}.js"></script><script>
  (async () => {
    window.parts = await Promise.all(["/config.json", "/signal/rig.wasm"].map((part) => fetch(part).then((a) => a.text()).catch(() => null)));
    await navigator.serviceWorker.register("/service-worker.js");
    const { active } = await navigator.serviceWorker.ready;
    active.postMessage({ parts: performance.getEntriesByType("resource").map((entry) => entry.name) });
  })();
</script>`;

const empty = await mkdtemp(join(tmpdir(), "offline-check-"));
const server = await serve(empty, (req, res, url, headers) => {
  state.asked.push(url.pathname);
  const give = (type, body) => (res.writeHead(200, { ...headers, "content-type": type }).end(body), true);
  if (url.pathname === "/service-worker.js") return give("text/javascript", worker);
  if (url.pathname === "/config.json") return give("application/json", `{"drive":"/api"}`);
  if (url.pathname === "/signal/rig.wasm") return give("application/wasm", `rig ${state.version}`);
  if (url.pathname === "/stage/index.html") return give("text/html", `<title>stage ${state.version}</title><script src="/stage/assets/s-${state.version}.js"></script>`);
  if (url.pathname === "/assets/slow.js") {
    res.writeHead(200, { ...headers, "content-type": "text/javascript" }).write("first");
    return half.free.then(() => res.end("second")), true;
  }
  if (/^\/(stage\/)?assets\//.test(url.pathname)) return give("text/javascript", `window.drawn = ${state.version}`);
  if (url.pathname.startsWith("/api/")) return give("application/json", "[]");
  if (url.pathname === "/") return give("text/html", "<title>landing</title>");
  return give("text/html", page());
});
const sockets = new Set();
server.on("connection", (socket) => { sockets.add(socket); socket.on("close", () => sockets.delete(socket)); });
const origin = `http://127.0.0.1:${server.address().port}`;
const away = () => new Promise((done) => { server.close(done); for (const socket of sockets) socket.destroy(); });

const chrome = await browser();
const evaluate = async (expression) => (await chrome.page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result.value;
const until = async (expression, ms = 20000) => {
  for (const end = Date.now() + ms; Date.now() < end; await wait(60)) if (await evaluate(`(async () => !!(${expression}))()`)) return true;
  return false;
};
const go = async (path, title) => {
  await evaluate("window.__left = true");
  await chrome.page("Page.navigate", { url: origin + path });
  return until(`!window.__left && document.readyState === "complete" && document.title === ${JSON.stringify(title)}`);
};
const kept = (path) => `await (await caches.open("app-page")).match(${JSON.stringify(path)})`;

try {
  check("the app opens", await go("/home", "app 1"));
  check("its page and parts are kept", (await until(kept("/home"))) && (await until(kept("/assets/app-1.js"))) && (await until(kept("/signal/rig.wasm"))) && (await until(kept("/config.json"))));
  check("the landing opens", await go("/", "landing"));
  check("and the stage", (await go("/stage/index.html", "stage 1")) && (await until(kept("/stage/assets/s-1.js"))));
  state.version = 2;
  check("a new version is given at once", (await go("/setlists/St.%20Anne", "app 2")) && (await evaluate("drawn")) === 2);
  check("and the last one's parts let go", await until(`(${kept("/assets/app-2.js")}) && !(${kept("/assets/app-1.js")})`));
  check("the stage's too", (await go("/stage/index.html", "stage 2")) && (await until(`(${kept("/stage/assets/s-2.js")}) && !(${kept("/stage/assets/s-1.js")})`)));
  await go("/home", "app 2");
  // Read as it comes, before all of it is here, let alone kept.
  const first = evaluate(`(async () => {
    window.slow = (await fetch("/assets/slow.js")).body.getReader();
    return new TextDecoder().decode((await window.slow.read()).value);
  })()`);
  check("a part is given as it comes", (await Promise.race([first, wait(10000)])) === "first");
  const parts = `performance.getEntriesByType("resource").map((entry) => entry.name).concat(location.origin + "/assets/slow.js")`;
  await evaluate(`navigator.serviceWorker.controller.postMessage({ parts: ${parts} })`);
  half.letGo();
  check("and kept once it's here", await until(kept("/assets/slow.js")));
  check("asked for once", state.asked.filter((path) => path === "/assets/slow.js").length === 1);
  await evaluate(`fetch("/api/orgs").then((a) => a.text())`);
  check("Drive's answers are never kept by the worker", !(await evaluate(`(async () => !!(${kept("/api/orgs")}))()`)));
  await away();
  check("with no network the app opens", (await go("/home", "app 2")) && (await evaluate("drawn")) === 2);
  check("with its parts", await until(`window.parts?.join() === '{"drive":"/api"},rig 2'`));
  check("at a setlist's address never opened too", await go("/setlists/sunday?song=2", "app 2"));
  check("the landing is the landing", await go("/", "landing"));
  check("and the stage draws", (await go("/stage/index.html", "stage 2")) && (await evaluate("drawn")) === 2);
} finally {
  await chrome.close();
  server.close();
  await rm(empty, { recursive: true, force: true });
}
const failed = results.filter((result) => !result.passed);
console.log(`${results.length - failed.length}/${results.length}`);
process.exit(failed.length ? 1 : 0);
