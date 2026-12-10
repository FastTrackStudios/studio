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
   * these scripts are served from.
   */
  static async open({ context, media, dist = new URL('.', import.meta.url), workers = 2, reportEvery = 8 }) {
    const [module] = await Promise.all([
      WebAssembly.compileStreaming(fetch(new URL('studio-web-engine.wasm', dist))),
      context.audioWorklet.addModule(new URL('engine-processor.js', dist)),
    ]);
    const state = globalThis.crossOriginIsolated ? new SharedArrayBuffer(6 * 8) : null;
    const node = new AudioWorkletNode(context, 'studio-engine', {
      numberOfInputs: 0,
      numberOfOutputs: 1,
      outputChannelCount: [2],
      processorOptions: { module, state, reportEvery },
    });
    node.connect(context.destination);
    return new StudioEngine(context, node, media, dist, workers, state);
  }

  constructor(context, node, media, dist, workers, state) {
    this.context = context;
    this.node = node;
    this.state = state ? new Float64Array(state) : null;
    this.report = null;
    this.listeners = new Set();
    this.pending = new Map();
    this.ref = 0;
    this.inFlight = 0;
    this.failures = [];
    this.described = new Map();
    this.decoders = Array.from({ length: workers }, () => {
      const worker = new Worker(new URL('decoder-worker.js', dist), { type: 'module' });
      worker.postMessage({ type: 'init', access: media.access(), rate: context.sampleRate });
      worker.onmessage = (event) => this.fromDecoder(event.data);
      return worker;
    });
    this.next = 0;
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
    } else if (m.type === 'done' || m.type === 'tapped') {
      const resolve = this.pending.get(m.ref);
      this.pending.delete(m.ref);
      resolve?.(m);
    }
  }

  fromDecoder(m) {
    if (m.type === 'chunk') {
      this.inFlight -= 1;
      this.node.port.postMessage({ type: 'land', id: m.id, chunk: m.chunk, samples: m.samples }, [m.samples.buffer]);
    } else if (m.type === 'described') {
      this.described.get(m.id)?.resolve(m);
    } else if (m.type === 'failed') {
      this.failures.push(m);
      if (m.chunk !== undefined) {
        this.inFlight -= 1;
        // Landed empty: the engine asks for it again when it next misses it.
        this.node.port.postMessage({ type: 'land', id: m.id, chunk: m.chunk, samples: new Float32Array(0) });
      } else {
        this.described.get(m.id)?.reject(new Error(m.why));
      }
    }
  }

  ask(message) {
    const ref = ++this.ref;
    return new Promise((resolve) => {
      this.pending.set(ref, resolve);
      this.node.port.postMessage({ ...message, ref });
    });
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
      promise.then((m) => this.node.port.postMessage({ type: 'describe', id, channels: m.channels, frames: m.frames, sourceRate: m.sourceRate }));
    }
    return this.described.get(id).promise;
  }

  /** Play `project` (a ProjectState as JSON): its media described first. */
  async load(project) {
    await Promise.all(mediaOf(project).map((id) => this.describe(id).catch((why) => this.failures.push({ id, why: String(why) }))));
    await this.settled();
    return this.command({ load: project });
  }

  /**
   * Fetch every chunk of every file described so far, and wait for them:
   * for a render offline, which runs faster than the network. A file keeps
   * at most 32 chunks (about 10 s at 48 kHz); past that, its first go.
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
    await this.command({ transport: { action: 'cancel_seek' } });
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

  close() {
    this.decoders.forEach((worker) => worker.terminate());
    this.node.disconnect();
  }
}
