// A song's files as the network comes and goes, and as the sign-in runs out:
// `node --test web/engine/test/found-again.test.mjs`. No browser: the worklet, the decoder
// workers and Drive's API are stand-ins.
import assert from 'node:assert/strict';
import { test } from 'node:test';

globalThis.location = new URL('http://localhost/');
const posted = [];
/** The files a probe finds, by id. */
let here = new Set();
globalThis.Worker = class {
  postMessage(m) {
    if (m.access) this.access = m.access;
    if (m.type !== 'probe' || m.id === 'stalled') return;
    const read = this.access.kind !== 'urls' || m.id in this.access.urls;
    const answer = read && here.has(m.id)
      ? { type: 'described', id: m.id, channels: 2, frames: 48000, sourceRate: 48000 }
      : { type: 'failed', id: m.id, why: 'Failed to fetch' };
    queueMicrotask(() => this.onmessage({ data: answer }));
  }
};

const { StudioEngine, DriveMedia } = await import('../js/studio-engine.js');

function engine(media) {
  const node = {
    port: {
      postMessage(m) {
        posted.push(m);
        if (m.ref) queueMicrotask(() => this.onmessage({ data: { type: 'done', ref: m.ref, refused: null } }));
      },
    },
  };
  return new StudioEngine({ sampleRate: 48000, state: 'running' }, node, media, new URL('http://localhost/'), 1, null);
}

const song = (...ids) => ({ items: ids.map((source) => ({ kind: 'audio', data: { source } })) });
const described = (id) => posted.some((m) => m.type === 'describe' && m.id === id);
const until = async (what) => {
  for (let n = 0; n < 60 && !what(); n++) await new Promise((later) => setTimeout(later, 50));
  assert.ok(what());
};

test('a stem that failed as the song came in is heard once it is found', async () => {
  here = new Set(['drums']);
  await engine({ access: () => ({}) }).load(song('drums', 'bass'));
  assert.ok(described('drums') && !described('bass'));
  here.add('bass');
  await until(() => described('bass'));
});

test('a stem that never answers holds up neither the song nor the next, and a song gone from is let go of', async () => {
  here = new Set(['drums', 'bass']);
  const playing = engine({ access: () => ({}) });
  playing.waited = 50;
  await playing.load(song('drums', 'stalled'));
  assert.ok(described('drums'));
  posted.length = 0;
  playing.inFlight = 1; // a piece of it on its way for ever
  await playing.load(song('bass', 'drums'));
  assert.ok(described('bass') && !posted.some((m) => m.type === 'forget' && m.id === 'drums'));
  playing.inFlight = 0;
  await playing.load(song('bass'));
  assert.ok(posted.some((m) => m.type === 'forget' && m.id === 'drums'));
  assert.deepEqual([...playing.described.keys()], ['bass']);
});

test('a song left while it loads lets go of nothing of the next', async () => {
  here = new Set(['drums', 'bass']);
  const playing = engine({ access: () => ({}) });
  const post = playing.node.port.postMessage;
  // The first song takes a while to reach the engine.
  playing.node.port.postMessage = function (m) {
    if (m.type === 'command' && m.json.includes('drums')) setTimeout(() => post.call(this, m), 60);
    else post.call(this, m);
  };
  const first = playing.load(song('drums'));
  await new Promise((later) => setTimeout(later, 30));
  await playing.load(song('bass'));
  await first;
  assert.ok(playing.described.has('bass'));
});

test('signing takes a sign-in fresh at the time, and goes on past one refused', async () => {
  let now = 0;
  const sent = [];
  let down = true;
  globalThis.fetch = async (_, { headers, body }) => {
    if (down) throw new TypeError('Failed to fetch');
    const { hash } = JSON.parse(body);
    sent.push([hash, headers.Authorization]);
    return hash === 'gone' ? { ok: false, status: 404 } : { ok: true, json: async () => ({ url: `/m/${hash}`, expires: 3600 }) };
  };
  here = new Set(['keys', 'voice']);
  const media = new DriveMedia({ space: 'org', fresh: async () => `token ${++now}` });
  const playing = engine(media);
  // The network gone as the song comes in: it's in, and heard once back.
  await playing.load(song('keys'));
  down = false;
  await until(() => sent.some(([hash]) => hash === 'keys'));
  await playing.load(song('gone', 'voice'));
  assert.deepEqual(Object.keys(media.access().urls), ['keys', 'voice']);
  assert.match(sent.find(([hash]) => hash === 'voice')[1], /^Bearer token [2-9]$/);
  await media.renew('voice');
  assert.equal(sent.filter(([hash]) => hash === 'voice').length, 2);
  playing.loads += 1; // let go of what's looked for
});
