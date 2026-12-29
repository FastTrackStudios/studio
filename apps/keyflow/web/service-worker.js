// Keyflow's page with no network. The page is asked for from the network
// first, always (a new version is never held back), and given as last fetched
// when the network doesn't answer; what is named by its hash (/assets) is kept
// for good. Drive's API and the sign-in are never touched: the songs are kept
// by the page (kept-drive-access).
//
// Two pages are kept, each by its own address: the app at /editor (/home is the
// same app), and the landing page at / with its files under /_site/. What is
// kept for / is never the app.

const CACHE = "keyflow-page";
// How long the network has to answer before what's kept is given, ms.
const PATIENCE = 4000;
const EDITOR = "/editor";
// A newer app page whose parts aren't all here yet. Until they are, with no
// network the version before opens, whole.
const NEXT = "/editor?next";

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(moved().then(() => self.clients.claim())));

const hashed = (url) => url.pathname.startsWith("/assets/");
// The app's own page, not where a sign-in comes back to, nor a file.
const isApp = (request, url) => request.mode === "navigate" && [EDITOR, "/home"].includes(url.pathname);
const isLanding = (request, url) => (request.mode === "navigate" && url.pathname === "/") || url.pathname.startsWith("/_site/");
const asked = (url) => url.pathname === "/config.json" || url.pathname.startsWith("/engine/");

self.addEventListener("fetch", (event) => {
  const { request } = event;
  const url = new URL(request.url);
  if (request.method !== "GET" || url.origin !== self.location.origin || request.headers.has("range")) return;
  if (hashed(url)) event.respondWith(kept(event, request));
  else if (isApp(request, url)) event.respondWith(newest(event, request, EDITOR));
  else if (isLanding(request, url)) event.respondWith(newest(event, request, url.pathname));
  else if (asked(url)) event.respondWith(newest(event, request, url.pathname));
});

// The app's page says so itself (index.html): kept as /editor also where a server gives it for `/`.
async function itsKey(key, answer) {
  return key === "/" && (await answer.clone().text()).includes('id="arriving"') ? EDITOR : key;
}

// The app was at `/` before the landing page was. What an older version of this kept there moves;
// if that version has kept the landing over it already, the app's page is asked for now. Either
// way opening with no network goes on working, with no visit to the app first.
async function moved() {
  const cache = await caches.open(CACHE);
  const page = await cache.match("/");
  const app = page && (await itsKey("/", page)) === EDITOR;
  if (!(await cache.match(EDITOR))) await (app ? cache.put(EDITOR, page.clone()) : cache.add(EDITOR)).catch(() => {});
  if (app) await cache.delete("/");
}

// What is being written down now.
const writing = new Set();

// By its hash: what's kept, else the network's, kept from then on. Given
// before it's kept: a new version's program is read as it comes, and doesn't
// wait for the disk.
async function kept(event, request) {
  const cache = await caches.open(CACHE);
  const found = await cache.match(request.url);
  if (found) return found;
  const answer = await fetch(request);
  if (answer.status === 200) {
    const written = cache.put(request.url, answer.clone()).catch(() => {}).then(() => writing.delete(written));
    writing.add(written);
    event.waitUntil(written);
  }
  return answer;
}

// The network's, kept as `key`; what's kept when it fails or is too slow.
async function newest(event, request, key) {
  const cache = await caches.open(CACHE);
  const network = fetch(request).then(async (answer) => {
    if (answer.status === 200) await keepPage(cache, await itsKey(key, answer), answer.clone()).catch(() => {});
    return answer;
  });
  // Kept even when it answers after what was kept has been given.
  event.waitUntil(network.catch(() => {}));
  const late = new Promise((done) => setTimeout(done, PATIENCE));
  const first = await Promise.race([network.catch(() => null), late]);
  // The server behind is gone (a proxy's 5xx): as good as no network.
  if (first && first.status < 500) return first;
  return (await cache.match(key)) ?? network;
}

// The files under /assets a page names.
const named = (text) => text.match(/\/assets\/[\w.\/-]+/g) ?? [];

async function keepPage(cache, key, answer) {
  const before = key === EDITOR && (await cache.match(EDITOR));
  if (!before) return cache.put(key, answer);
  const same = (await before.text()) === (await answer.clone().text());
  return same ? cache.delete(NEXT) : cache.put(NEXT, answer);
}

// What the open page is made of: kept, and the parts of older versions let go.
self.addEventListener("message", (event) => {
  if (Array.isArray(event.data?.parts)) event.waitUntil(keepParts(event.data.parts));
});

async function keepParts(parts) {
  // One that's still being written isn't asked for again.
  await Promise.all(writing);
  const cache = await caches.open(CACHE);
  const mine = new Set(parts.map((part) => new URL(part)).filter((url) => url.origin === self.location.origin && hashed(url)).map((url) => url.href));
  for (const file of [EDITOR, "/config.json"]) {
    if (!(await cache.match(file))) await cache.add(file).catch(() => {});
  }
  await Promise.all([...mine].map(async (href) => (await cache.match(href)) || cache.add(href).catch(() => {})));
  // Only once every part of this page is kept: until then the last version's stay.
  const all = await Promise.all([...mine].map((href) => cache.match(href)));
  if (!mine.size || !all.every(Boolean)) return;
  // Is the newer page the one that is open? Then it's whole now, and the one to open from here on.
  const next = await cache.match(NEXT);
  if (next) {
    const before = named(await (await cache.match(EDITOR)).text());
    const added = named(await next.clone().text()).filter((path) => !before.includes(path));
    if (!added.length || added.some((path) => mine.has(new URL(path, self.location.origin).href))) {
      await cache.put(EDITOR, next);
      await cache.delete(NEXT);
    } else return;
  }
  // The sound, fetched at the first Play, is named by /engine/sound.json.
  const sound = await cache.match("/engine/sound.json").then((answer) => answer?.json()).catch(() => null);
  for (const name of Object.values(sound ?? {})) mine.add(new URL(name, new URL("/engine/", self.location.origin)).href);
  for (const request of await cache.keys()) {
    const url = new URL(request.url);
    if (hashed(url) && !mine.has(url.href)) await cache.delete(request);
  }
}
