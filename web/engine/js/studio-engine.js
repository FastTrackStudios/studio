// The web engine, from the page: starts the worklet, routes media between
// the decoders and the engine, and runs commands.
//
//   import { StudioEngine, HttpRangeMedia } from './studio-engine.js';
//   const context = new AudioContext({ sampleRate: 48000, latencyHint: 'playback' });
//   const engine = await StudioEngine.open({ context, media: new HttpRangeMedia('/media/') });
//   await engine.load(project);          // a ProjectState, as JSON
//   await engine.play();
//
// Media access is the data-access trait of docs/web.md: here its fixture
// form, HttpRangeMedia (plain HTTP range requests under a base URL, as
// Drive's node serves `/studio/api/fetch`). A media id is the item's
// `source`, resolved against the base.
//
// Needs a cross-origin isolated page (COOP same-origin, COEP require-corp)
// only for the shared playhead (`engine.playhead()`); everything else works
// without it.

export const CHUNK = 16384;
/** How many failures are kept, to be looked at. */
const FAILURES = 50;

/** How long a song waits for a file's description, or for sound on its way, before it comes in without (ms). */
const WAITED = 5000;

/** The engine's input channels (`INPUT_CHANNELS` in the crate). */
export const INPUT_CHANNELS = 8;

/** Media read by HTTP range requests under `base`. */
export class HttpRangeMedia {
  constructor(base) {
    this.base = new URL(base, location.href).href;
  }

  /** What the decoders are told: plain data, sent to a worker. */
  access() {
    return { kind: 'http', base: this.base };
  }
}

/** Every audio item's media id in a project (its JSON). */
/**
 * Media read from Drive (docs/web.md, "Data access"): each file signed
 * once by the node (`POST {api}/media/sign`) and range-read through the
 * signed URL (`{api}/m/{token}`, 206) on the app's own origin, so the
 * decoder workers need no token. `source(id)` turns an item's `source`
 * into the sign body: `{hash}` (a proxy in the media store, the default)
 * or `{location, path}`. The sign request carries the page's sign-in
 * (the `drive_token` cookie), or a bearer: what `fresh()` gives at the
 * time (a sign-in runs out within a set), else `token`.
 */
export class DriveMedia {
  constructor({ api = '/studio/api', space, token = null, fresh = null, source = (id) => ({ hash: id }), ttl = 3600 } = {}) {
    this.api = new URL(api.endsWith('/') ? api : `${api}/`, location.href);
    Object.assign(this, { space, token, fresh, source, ttl });
    this.urls = new Map();
  }

  /**
   * Sign every id not signed yet, or about to expire (within 5 min). Those
   * that could be are, though another is refused (thrown).
   */
  async prepare(ids) {
    const now = Date.now() / 1000;
    const due = ids.filter((id) => !(this.urls.get(id)?.expires > now + 300));
    if (!due.length) return;
    const token = (await this.fresh?.()) ?? this.token;
    const signed = await Promise.allSettled(due.map(async (id) => {
      const response = await fetch(new URL(`media/sign?space=${encodeURIComponent(this.space)}`, this.api), {
        method: 'POST',
        signal: AbortSignal.timeout(WAITED),
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json', ...(token ? { Authorization: `Bearer ${token}` } : {}) },
        body: JSON.stringify({ ...this.source(id), ttl: this.ttl }),
      });
      if (!response.ok) throw new Error(`${id}: signing refused (${response.status})`);
      const { url, expires } = await response.json();
      // Relative to the API base: `/m/TOKEN` → `{api}/m/TOKEN`.
      this.urls.set(id, { url: new URL(url.replace(/^\//, ''), this.api).href, expires: expires > 1e9 ? expires : now + expires });
    }));
    const refused = signed.find((each) => each.status === 'rejected');
    if (refused) throw refused.reason;
  }

  /** `id` signed anew: what it was read by may have run out. */
  async renew(id) {
    this.urls.delete(id);
    await this.prepare([id]);
  }

  access() {
    return { kind: 'urls', urls: Object.fromEntries([...this.urls].map(([id, { url }]) => [id, url])) };
  }
}

export function mediaOf(project) {
  const ids = new Set();
  const visit = (value) => {
    if (Array.isArray(value)) value.forEach(visit);
    else if (value && typeof value === 'object') {
      if (value.kind === 'audio' && value.data && typeof value.data.source === 'string') ids.add(value.data.source);
      Object.values(value).forEach(visit);
    }
  };
  visit(project);
  return [...ids];
}

export class StudioEngine {
  /**
   * Start the engine on `context` (an AudioContext, or an
   * OfflineAudioContext for a render). `dist` is where the module and
   * these scripts are served from. `instrument` answers a sampled
   * instrument's name with its `.signalpack`'s bytes (a Uint8Array), or null;
   * `brought` is told each one's name when it's in, or its name and why not.
   * `module` is the engine's, when it's served by another name.
   */
  static async open({ context, media, instrument = null, brought = null, dist = new URL('.', import.meta.url), module: served = new URL('studio-web-engine.wasm', dist), workers = 2, reportEvery = 8 }) {
    const [module] = await Promise.all([
      WebAssembly.compileStreaming(fetch(served)),
      context.audioWorklet.addModule(new URL('engine-processor.js', dist)),
    ]);
    const state = globalThis.crossOriginIsolated ? new SharedArrayBuffer(6 * 8) : null;
    const node = new AudioWorkletNode(context, 'studio-engine', {
      numberOfInputs: 1,
      numberOfOutputs: 1,
      outputChannelCount: [2],
      // Input channels as they are, one per channel a track can take.
      channelCount: INPUT_CHANNELS,
      channelCountMode: 'explicit',
      channelInterpretation: 'discrete',
      processorOptions: { module, state, reportEvery },
    });
    node.connect(context.destination);
    return new StudioEngine(context, node, media, dist, workers, state, { instrument, brought });
  }

  constructor(context, node, media, dist, workers, state, { instrument = null, brought = null } = {}) {
    this.context = context;
    this.node = node;
    this.media = media;
    this.instrument = instrument;
    this.brought = brought;
    this.state = state ? new Float64Array(state) : null;
    this.report = null;
    this.listeners = new Set();
    this.pending = new Map();
    this.ref = 0;
    this.inFlight = 0;
    this.failures = [];
    // The files whose chunks fail, how many times running.
    this.failing = new Map();
    this.described = new Map();
    this.decoders = Array.from({ length: workers }, () => {
      const worker = new Worker(new URL('decoder-worker.js', dist), { type: 'module' });
      worker.postMessage({ type: 'init', access: media.access(), rate: context.sampleRate });
      worker.onmessage = (event) => this.fromDecoder(event.data);
      return worker;
    });
    this.next = 0;
    this.waited = WAITED;
    node.port.onmessage = (event) => this.fromEngine(event.data);
  }

  decoder() {
    this.next = (this.next + 1) % this.decoders.length;
    return this.decoders[this.next];
  }

  fromEngine(m) {
    if (m.type === 'wants') {
      for (const [id, chunk] of m.list) {
        this.inFlight += 1;
        this.decoder().postMessage({ type: 'chunk', id, chunk });
      }
    } else if (m.type === 'report') {
      this.report = m.report;
      this.listeners.forEach((listener) => listener(m.report));
    } else if (m.type === 'instruments') {
      m.list.forEach((name) => this.bring(name));
    } else if (m.type === 'done' || m.type === 'tapped') {
      const resolve = this.pending.get(m.ref);
      this.pending.delete(m.ref);
      resolve?.(m);
    }
  }

  fromDecoder(m) {
    if (m.type === 'chunk') {
      this.inFlight -= 1;
      if (this.failing.delete(m.id)) this.media.trouble?.(m.id, null);
      this.node.port.postMessage({ type: 'land', id: m.id, chunk: m.chunk, samples: m.samples }, [m.samples.buffer]);
    } else if (m.type === 'described') {
      this.described.get(m.id)?.resolve(m);
    } else if (m.type === 'failed') {
      this.failures.push(m);
      if (this.failures.length > FAILURES) this.failures.shift();
      if (m.chunk !== undefined) {
        this.inFlight -= 1;
        this.again(m);
      } else {
        const failed = this.described.get(m.id);
        // Asked about again, it is probed again.
        this.described.delete(m.id);
        failed?.reject(new Error(m.why));
      }
    }
  }

  /**
   * A chunk that couldn't be had: `media` says anew where its file is (a
   * signed URL runs out), and the engine asks for it again, each time a
   * while later.
   */
  async again({ id, chunk, why }) {
    const times = (this.failing.get(id) ?? 0) + 1;
    this.failing.set(id, times);
    if (times > 1) this.media.trouble?.(id, why);
    await new Promise((later) => setTimeout(later, Math.min(8000, 250 * 2 ** (times - 1))));
    try {
      await this.media.renew?.(id);
      this.access();
    } catch {
      // Not to be had now: said by the next chunk that fails.
    }
    // Landed empty, it is asked for again when it's next missed.
    this.node.port.postMessage({ type: 'land', id, chunk, samples: new Float32Array(0) });
  }

  /** The workers told how media is read now. */
  access() {
    const access = this.media.access();
    for (const worker of this.decoders) worker.postMessage({ type: 'access', access });
  }

  ask(message, transfer = []) {
    const ref = ++this.ref;
    return new Promise((resolve) => {
      this.pending.set(ref, resolve);
      this.node.port.postMessage({ ...message, ref }, transfer);
    });
  }

  /** The instrument `name` fetched and handed over: silent until it's in. */
  async bring(name) {
    try {
      const pack = await this.instrument?.(name);
      if (!pack) throw new Error('nobody has it');
      const { refused } = await this.ask({ type: 'instrument', name, pack }, [pack.buffer]);
      if (refused) throw new Error(refused.why);
      this.brought?.(name, null);
    } catch (why) {
      this.failures.push({ instrument: name, why: String(why) });
      this.brought?.(name, (why && why.message) || String(why));
    }
  }

  /** Run a command; resolves with null, or the refusal. */
  async command(command) {
    const done = await this.ask({ type: 'command', json: JSON.stringify(command) });
    return done.refused;
  }

  /** Tell the engine what a media file is (probed by a decoder). */
  describe(id) {
    if (!this.described.has(id)) {
      let resolve, reject;
      const promise = new Promise((yes, no) => ((resolve = yes), (reject = no)));
      this.described.set(id, { promise, resolve, reject });
      this.decoder().postMessage({ type: 'probe', id });
      promise.then((m) => this.node.port.postMessage({ type: 'describe', id, channels: m.channels, frames: m.frames, sourceRate: m.sourceRate }), () => {});
    }
    return this.described.get(id).promise;
  }

  /** `id` described from where `media` says it is now; one that failed is probed again. */
  async found(id) {
    this.access();
    try {
      return await this.describe(id);
    } catch (why) {
      this.described.delete(id);
      throw why;
    }
  }

  /** Let go of `id`, here, in the workers and in the engine: nothing plays it any more. */
  forget(id) {
    this.described.delete(id);
    this.failing.delete(id);
    for (const worker of this.decoders) worker.postMessage({ type: 'forget', id });
    this.node.port.postMessage({ type: 'forget', id });
  }

  /**
   * Play `project` (a ProjectState as JSON): its media described first.
   * Another loaded meanwhile, this one is let go. A file that can't be had
   * now (the network gone for a moment) is heard once it can.
   */
  async load(project) {
    const mine = (this.loads = (this.loads ?? 0) + 1);
    const ids = mediaOf(project);
    if (this.media.prepare) {
      await this.media.prepare(ids).catch((why) => this.failures.push({ why: String(why) }));
      this.access();
    }
    const missing = [];
    // One that says nothing holds up neither the others nor the next song.
    await Promise.all(ids.map((id) => this.soon(this.describe(id)).catch((why) => {
      this.failures.push({ id, why: String(why) });
      missing.push(id);
    })));
    await this.soon(this.settled()).catch(() => {});
    if (mine !== this.loads) throw new Error('another song was loaded');
    const refused = await this.command({ load: project });
    // The songs before let go of: a long set doesn't fill the memory.
    if (!refused && mine === this.loads) [...this.described.keys()].filter((id) => !ids.includes(id)).forEach((id) => this.forget(id));
    this.findLater(missing, mine);
    return refused;
  }

  /** What `promise` comes to, unless that takes longer than `waited`. */
  soon(promise) {
    let late;
    const over = new Promise((_, fail) => (late = setTimeout(() => fail(new Error('nothing came in time')), this.waited)));
    return Promise.race([promise, over]).finally(() => clearTimeout(late));
  }

  /** The files `ids` of load `mine` looked for again and again, until each is found or another project is loaded. */
  async findLater(ids, mine) {
    for (let wait = 1000; ids.length; wait = Math.min(8000, wait * 2)) {
      await new Promise((later) => setTimeout(later, wait));
      if (mine !== this.loads || this.context.state === 'closed') return;
      const looked = await Promise.all(ids.map(async (id) => {
        try {
          await this.media.renew?.(id);
          await this.found(id);
          return null;
        } catch {
          return id;
        }
      }));
      ids = looked.filter((id) => id !== null);
    }
  }

  /**
   * Fetch every chunk of every file described so far, and wait for them:
   * for a render offline, which runs faster than the network. A file keeps
   * at most 64 chunks (about 22 s at 48 kHz); past that, its first go.
   */
  async prefetch() {
    for (const [id, entry] of this.described) {
      const file = await entry.promise;
      for (let chunk = 0; chunk < Math.ceil(file.frames / CHUNK); chunk++) {
        this.inFlight += 1;
        this.decoder().postMessage({ type: 'chunk', id, chunk });
      }
    }
    await this.settled();
  }

  /** Resolves once no chunk is being fetched. */
  async settled() {
    // A round trip through the worklet first, so its last asks are out.
    await this.ask({ type: 'ping' });
    while (this.inFlight > 0) await new Promise((resolve) => setTimeout(resolve, 5));
  }

  play() {
    return this.command({ transport: { action: 'play' } });
  }

  stop() {
    return this.command({ transport: { action: 'stop' } });
  }

  seek(seconds) {
    return this.command({ transport: { action: 'seek', seconds } });
  }

  loop(start, end, on = true) {
    return this.command({ transport: { action: 'set_loop_range', start, end } }).then(() => this.command({ transport: { action: 'set_looping', on } }));
  }

  tempo(bpm) {
    return this.command({ transport: { action: 'set_tempo', bpm } });
  }

  /** An edit to the project: any action the project takes. */
  act(action) {
    return this.command({ project: action });
  }

  /** The next `frames` frames the engine plays, as they're played. */
  async tap(frames) {
    const tapped = await this.ask({ type: 'tap', frames });
    return { left: tapped.left, right: tapped.right };
  }

  /** Each report (about every 21 ms at 48 kHz). Returns an unsubscribe. */
  onReport(listener) {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  /** The playhead from shared memory, if the page is isolated: no message. */
  playhead() {
    if (!this.state) return this.report && { seconds: this.report.seconds, playing: this.report.transport.playing };
    return { seconds: this.state[0], playing: this.state[1] === 1, frames: this.state[2], underruns: this.state[3] };
  }

  /**
   * Input `channel` (0–7): an AudioNode to connect a source to. A track
   * whose input is `{audio: {channel}}`, armed and monitored, hears it
   * (mixed to mono, as the desktop's input channel is one channel).
   */
  input(channel) {
    if (!(channel >= 0 && channel < INPUT_CHANNELS)) throw new RangeError(`no input channel ${channel}`);
    if (!this.merger) {
      this.merger = this.context.createChannelMerger(INPUT_CHANNELS);
      this.merger.connect(this.node);
      this.inputs = [];
    }
    if (!this.inputs[channel]) {
      const into = new GainNode(this.context, { channelCount: 1, channelCountMode: 'explicit', channelInterpretation: 'speakers' });
      into.connect(this.merger, 0, channel);
      this.inputs[channel] = into;
    }
    return this.inputs[channel];
  }

  /**
   * Signal's rig into the engine, where its track would be
   * (docs/web.md, "Signal's processor"): the 'signal-rig' node's output
   * into input `channel`, no longer straight to the speakers. Make the rig
   * with `SignalRig.create({ context: engine.context, connect: false })`.
   */
  mountSignal(rig, channel) {
    rig.node.disconnect();
    rig.node.connect(this.input(channel));
    return rig;
  }

  /**
   * Follow the show's transport over a WebSocket (the Synced and Follow
   * modes): see ShowLink. Returns the link; `link.close()` stops following.
   */
  follow(url) {
    return new ShowLink(this, url);
  }

  close() {
    this.link?.close();
    this.decoders.forEach((worker) => worker.terminate());
    this.node.disconnect();
  }
}

/**
 * The page's end of the show link: a WebSocket to whoever relays the show
 * (the Tracks holder, through Drive's node). Messages, as JSON:
 *   out  {type: 'ping', t1}                        t1: this engine's clock, µs
 *   in   {type: 'pong', t1, t2, t3}                t2, t3: the show's clock, µs
 *   in   {type: 'position', seconds, at_micros, playing, rate}   the leader's transport
 * The engine's clock is the audio context's, so a ping is stamped with
 * `context.currentTime`. Pings go every `every` ms (10 Hz: the estimator's
 * window is about 3 s). A connection that drops is made again, `again` ms
 * later, until the link is closed; the engine goes on as last told meanwhile.
 */
export class ShowLink {
  constructor(engine, url, { every = 100, again = 1000 } = {}) {
    this.engine = engine;
    engine.link?.close();
    engine.link = this;
    this.join(url, again);
    this.timer = setInterval(() => this.ping(), every);
  }

  join(url, again) {
    this.socket = new WebSocket(url);
    this.socket.onmessage = (event) => this.heard(JSON.parse(event.data));
    this.socket.onclose = () => {
      if (!this.closed) this.waiting = setTimeout(() => this.join(url, again), again);
    };
  }

  /**
   * The engine's clock now, µs, read continuously. `currentTime` moves a
   * quantum (2.7 ms) at a time, so a ping answered within one read a
   * round trip of 0 against the show's few µs, and the estimator drops a
   * negative trip: every sample, on a fast network. The output timestamp
   * pairs the context's time with `performance.now()`, which runs between
   * quanta; the latencies bring it from what's heard to what's rendered
   * (the engine's clock). Never goes back.
   */
  now() {
    const context = this.engine.context;
    const stamp = context.getOutputTimestamp?.();
    let now = context.currentTime * 1e6;
    if (stamp && stamp.performanceTime > 0) {
      const ahead = (context.baseLatency ?? 0) + (context.outputLatency ?? 0);
      now = (stamp.contextTime + ahead + (performance.now() - stamp.performanceTime) / 1000) * 1e6;
    }
    this.last = Math.max(this.last ?? -Infinity, now);
    return this.last;
  }

  ping() {
    if (this.socket.readyState === WebSocket.OPEN) this.socket.send(JSON.stringify({ type: 'ping', t1: this.now() }));
  }

  heard(m) {
    if (m.type === 'pong') {
      this.engine.command({ clock: { sent: m.t1, there: m.t2, answered: m.t3, received: this.now() } });
    } else if (m.type === 'position') {
      this.engine.command({ follow: { seconds: m.seconds, at_micros: m.at_micros, playing: m.playing, rate: m.rate ?? 1 } });
    }
  }

  close() {
    this.closed = true;
    clearInterval(this.timer);
    clearTimeout(this.waiting);
    this.socket.close();
    if (this.engine.link === this) this.engine.link = null;
    return this.engine.command({ follow: null });
  }
}
