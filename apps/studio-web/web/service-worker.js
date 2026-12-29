// Session's, Signal's, Ignition's and FastTrackStudio's page with no network
// (Keyflow's is apps/keyflow/web/service-worker.js). Everything is asked for
// from the network first, always (a new version is never held back), and given
// as last fetched when the network doesn't answer; what is named by its hash
// (/assets) is kept for good. Drive's API and the sign-in are never touched:
// the setlists and songs are kept by the page (kept-drive-access).
//
// The app is one page at every address of it (/home, /setlists/<id>, …), kept
// once, as /home. The landing page at / is kept apart, with its files.

const CACHE = "app-page";
// How long the network has to answer before what's kept is given, ms.
const PATIENCE = 4000;
const APP = "/home";
// A newer page of the app whose parts aren't all here yet. Until they are, with
// no network the version before opens, whole.
const NEXT = "/home?next";
const STAGE = "/stage/index.html";

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));

const hashed = (url) => /^\/(stage\/)?assets\//.test(url.pathname);
const isLanding = (request, url) => (request.mode === "navigate" && url.pathname === "/") || url.pathname.startsWith("/_site/");
// An address of the app: not a file (a setlist's name may have a dot), nor where a sign-in comes back to.
const isApp = (request, url) => request.mode === "navigate" && !/^\/(auth|landing)\/|\.(html|js|json|css|png|svg|txt|wasm|webmanifest)$/.test(url.pathname);
// The engine, Signal's rig and the stage: the programs, and not the made-up songs' recordings.
const isPart = (url) => url.pathname === "/config.json" || (/^\/(engine|signal|stage)\//.test(url.pathname) && !url.pathname.startsWith("/engine/media/"));

self.addEventListener("fetch", (event) => {
  const { request } = event;
  const url = new URL(request.url);
  if (request.method !== "GET" || url.origin !== self.location.origin || request.headers.has("range")) return;
  if (hashed(url)) event.respondWith(kept(event, request));
  else if (isLanding(request, url) || isPart(url)) event.respondWith(newest(event, request, url.pathname));
  else if (isApp(request, url)) event.respondWith(newest(event, request, APP));
});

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
// Given before it's kept: at a first visit the whole app is being kept, and
// whatever waits for that waits many seconds.
async function newest(event, request, key) {
  const network = fetch(request);
  // Kept even when it answers after what was kept has been given.
  const keeping = network.then(async (answer) => {
    if (answer.status !== 200) return;
    const copy = answer.clone();
    await keep(await caches.open(CACHE), key, copy);
  });
  event.waitUntil(keeping.catch(() => {}));
  const late = new Promise((done) => setTimeout(done, PATIENCE));
  const first = await Promise.race([network.catch(() => null), late]);
  // The server behind is gone (a proxy's 5xx): as good as no network.
  if (first && first.status < 500) return first;
  return (await (await caches.open(CACHE)).match(key)) ?? network;
}

// The files under /assets a page names.
const named = (text) => text.match(/\/assets\/[\w.\/-]+/g) ?? [];

async function keep(cache, key, answer) {
  const before = key === APP && (await cache.match(APP));
  if (before) {
    const same = (await before.text()) === (await answer.clone().text());
    return same ? cache.delete(NEXT) : cache.put(NEXT, answer);
  }
  // Another version of the stage: the last one's parts go, before it asks for its own.
  if (key === STAGE) {
    const [was, is] = await Promise.all([cache.match(key).then((page) => page?.text()), answer.clone().text()]);
    if (was !== undefined && was !== is) await letGo(cache, (url) => url.pathname.startsWith("/stage/assets/"));
  }
  await cache.put(key, answer);
}

async function letGo(cache, old) {
  for (const request of await cache.keys()) if (old(new URL(request.url))) await cache.delete(request);
}

// What the open page is made of: kept, and the parts of older versions let go.
self.addEventListener("message", (event) => {
  if (Array.isArray(event.data?.parts)) event.waitUntil(keepParts(event.data.parts));
});

async function keepParts(parts) {
  // One that's still being written isn't asked for again.
  await Promise.all(writing);
  const cache = await caches.open(CACHE);
  const mine = parts.map((part) => new URL(part)).filter((url) => url.origin === self.location.origin);
  const own = (url) => url.pathname.startsWith("/assets/");
  const assets = new Set(mine.filter(own).map((url) => url.href));
  // Fetched before the worker was there to see it.
  const files = new Set([APP, "/config.json", ...mine.filter((url) => isPart(url) && !hashed(url)).map((url) => url.pathname)]);
  await Promise.all([...files, ...assets].map(async (file) => (await cache.match(file)) || cache.add(file).catch(() => {})));
  // Only once every part of this page is kept: until then the last version's stay.
  const all = await Promise.all([...assets].map((href) => cache.match(href)));
  if (!assets.size || !all.every(Boolean)) return;
  // Is the newer page the one that is open? Then it's whole now, and the one to open from here on.
  const next = await cache.match(NEXT);
  if (next) {
    const before = named(await (await cache.match(APP)).text());
    const added = named(await next.clone().text()).filter((path) => !before.includes(path));
    if (added.length && !added.some((path) => assets.has(new URL(path, self.location.origin).href))) return;
    await cache.put(APP, next);
    await cache.delete(NEXT);
  }
  await letGo(cache, (url) => own(url) && !assets.has(url.href));
}
