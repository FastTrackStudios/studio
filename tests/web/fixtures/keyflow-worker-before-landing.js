// Keyflow's page with no network. The page is asked for from the network
// first, always (a new version is never held back), and given as last fetched
// when the network doesn't answer; what is named by its hash (/assets) is kept
// for good. Drive's API and the sign-in are never touched: the songs are kept
// by the page (kept-drive-access).

const CACHE = "keyflow-page";
// How long the network has to answer before what's kept is given, ms.
const PATIENCE = 4000;

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));

const hashed = (url) => url.pathname.startsWith("/assets/");
// The app's own page: `/`, not where a sign-in comes back to, nor a file.
const isPage = (request, url) => request.mode === "navigate" && url.pathname === "/";
const asked = (url) => url.pathname === "/config.json" || url.pathname.startsWith("/engine/");

self.addEventListener("fetch", (event) => {
  const { request } = event;
  const url = new URL(request.url);
  if (request.method !== "GET" || url.origin !== self.location.origin || request.headers.has("range")) return;
  if (hashed(url)) event.respondWith(kept(request));
  else if (isPage(request, url)) event.respondWith(newest(event, request, "/"));
  else if (asked(url)) event.respondWith(newest(event, request, url.pathname));
});

// By its hash: what's kept, else the network's, kept from then on.
async function kept(request) {
  const cache = await caches.open(CACHE);
  const found = await cache.match(request.url);
  if (found) return found;
  const answer = await fetch(request);
  if (answer.status === 200) await cache.put(request.url, answer.clone()).catch(() => {});
  return answer;
}

// The network's, kept as `key`; what's kept when it fails or is too slow.
async function newest(event, request, key) {
  const cache = await caches.open(CACHE);
  const network = fetch(request).then(async (answer) => {
    if (answer.status === 200) await cache.put(key, answer.clone()).catch(() => {});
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

// What the open page is made of: kept, and the parts of older versions let go.
self.addEventListener("message", (event) => {
  if (Array.isArray(event.data?.parts)) event.waitUntil(keepParts(event.data.parts));
});

async function keepParts(parts) {
  const cache = await caches.open(CACHE);
  const mine = new Set(parts.map((part) => new URL(part)).filter((url) => url.origin === self.location.origin && hashed(url)).map((url) => url.href));
  for (const file of ["/", "/config.json"]) {
    if (!(await cache.match(file))) await cache.add(file).catch(() => {});
  }
  await Promise.all([...mine].map(async (href) => (await cache.match(href)) || cache.add(href).catch(() => {})));
  // Only once every part of this page is kept: until then the last version's stay.
  const all = await Promise.all([...mine].map((href) => cache.match(href)));
  if (!mine.size || !all.every(Boolean)) return;
  // The sound, fetched at the first Play, is named by /engine/sound.json.
  const sound = await cache.match("/engine/sound.json").then((answer) => answer?.json()).catch(() => null);
  for (const name of Object.values(sound ?? {})) mine.add(new URL(name, new URL("/engine/", self.location.origin)).href);
  for (const request of await cache.keys()) {
    const url = new URL(request.url);
    if (hashed(url) && !mine.has(url.href)) await cache.delete(request);
  }
}
