// Keyflow's sound, from the page: starts the worklet, fetches the piano and
// the song's recording, and plays what the chart says.
//
//   const context = new AudioContext();            // made in the press that plays
//   context.resume();
//   const engine = await KeyflowEngine.open({ context, resolve: async (id) => url });
//   engine.follow(followJson);                     // keyflow-playback's Follow, as JSON
//   engine.mix(0.5);
//   engine.play(12.5);                             // from 12.5 s on the song's timeline
//   engine.position();                             // seconds while it plays, else null
//   engine.silent();                               // why something isn't heard, else null
//
// Nothing is fetched until `open`, which the app calls at the first press of
// Play: this module, the worklet, the wasm module (~2 MB), the piano (a
// `.signalpack` served beside it, named by its hash in `piano/piano.json`),
// then, when a chart names one, its recording through `resolve` (the app's
// way from the id the chart names to a URL: a signed Drive URL, or a plain
// one). A recording is read whole and decoded by the browser
// (`decodeAudioData`: wav, mp3, m4a/aac, flac, ogg, at the context's rate),
// then landed in the worklet a second at a time; it plays from the worklet's
// memory, so nothing the page does (engraving a chart) can make it stutter.

const PIECE = 48000;
const encoder = new TextEncoder();
const decoder = new TextDecoder();

const words = (why) => (why && why.message) || String(why);
const nameOf = (id) => id.split('/').pop() || id;

export class KeyflowEngine {
  /**
   * Start the engine on `context` (an AudioContext made, and resumed, in
   * the press: a browser lets audio start from one). `dist` is where this
   * module and the others are served from.
   */
  static async open({ context, resolve = null, dist = new URL('.', import.meta.url), reportEvery = 8 }) {
    const base = new URL(dist, location.href);
    const engine = new KeyflowEngine(context, resolve);
    engine.opened = engine.start(base, reportEvery);
    await engine.opened;
    return engine;
  }

  constructor(context, resolve) {
    this.context = context;
    this.resolve = resolve;
    this.node = null;
    this.piano = 'loading';
    this.pianoWhy = null;
    // Recordings by id: 'loading', 'ready', or why not.
    this.recordings = new Map();
    this.report = null;
    this.reports = 0;
    this.maxima = { piano: 0, recording: 0 };
    this.intent = { playing: false, ref: 0, from: 0, started: false };
    this.pending = new Map();
    this.ref = 0;
    this.followed = null;
    this.mixed = null;
    this.closed = false;
    this.landings = Promise.resolve();
    globalThis.keyflowEngine = this;
    this.said('opening');
    // A tab shown again, a call over: a context the system stopped goes on
    // when it's asked to (a press; a browser may refuse otherwise).
    context.addEventListener?.('statechange', () => this.revive());
    this.visible = () => document.visibilityState === 'visible' && this.revive();
    document.addEventListener('visibilitychange', this.visible);
  }

  /** The app's root says what the engine is: opening, open, failed, closed. */
  said(state) {
    document.documentElement.setAttribute('data-keyflow-sound', state);
  }

  async start(base, reportEvery) {
    try {
      const url = (name) => new URL(name, base);
      // The piano's file is named by its hash; its bytes fetch while the module compiles.
      const piano = this.fetchPiano(url);
      const [module] = await Promise.all([
        compile(url('keyflow-web-engine.wasm')),
        this.context.audioWorklet.addModule(url('keyflow-processor.js')),
      ]);
      this.node = new AudioWorkletNode(this.context, 'keyflow-engine', {
        numberOfInputs: 0,
        numberOfOutputs: 1,
        outputChannelCount: [2],
        processorOptions: { module, reportEvery },
      });
      this.node.connect(this.context.destination);
      await new Promise((ready) => {
        this.node.port.onmessage = (event) => {
          if (event.data.type === 'ready') ready();
          else this.fromEngine(event.data);
        };
      });
      this.node.port.onmessage = (event) => this.fromEngine(event.data);
      this.said('open');
      // The piano goes in when its bytes are here; the page is told when it's sounding.
      piano.then(
        (bytes) => this.node.port.postMessage({ type: 'piano', bytes }, [bytes]),
        (why) => this.pianoFailed(`The piano isn't here: ${words(why)}`),
      );
      if (this.followed !== null) this.follow(this.followed);
      if (this.mixed !== null) this.mix(this.mixed);
      this.revive();
    } catch (why) {
      this.said('failed');
      this.pianoFailed(`Keyflow's sound didn't start: ${words(why)}`);
      throw why;
    }
  }

  async fetchPiano(url) {
    const manifest = await fetch(url('piano/piano.json'));
    if (!manifest.ok) throw new Error(`piano.json: ${manifest.status}`);
    const { pack } = await manifest.json();
    const response = await fetch(url(`piano/${pack}`));
    if (!response.ok) throw new Error(`${pack}: ${response.status}`);
    return response.arrayBuffer();
  }

  pianoFailed(why) {
    this.piano = 'failed';
    this.pianoWhy = why;
  }

  fromEngine(m) {
    switch (m.type) {
      case 'report': {
        this.report = { seconds: m.numbers[0], playing: m.numbers[1] === 1, frames: m.numbers[2], acked: m.acked };
        this.maxima.piano = Math.max(this.maxima.piano, m.numbers[3]);
        this.maxima.recording = Math.max(this.maxima.recording, m.numbers[4]);
        this.reports += 1;
        if (m.numbers[5] === 1 && this.piano === 'loading') this.piano = 'ready';
        break;
      }
      case 'piano':
        if (m.ok) this.piano = 'ready';
        else this.pianoFailed(`The piano didn't load: ${decoder.decode(m.why).replace(/^the piano didn't load: /, '')}`);
        break;
      case 'followed':
      case 'media':
        this.pending.get(m.ref ?? m.id)?.(m);
        break;
    }
  }

  ask(message, key) {
    return new Promise((answer) => {
      this.pending.set(key, answer);
      this.node.port.postMessage(message);
    });
  }

  /**
   * Play what `json` says from now on (a chart changed: the notes under the
   * playhead carry on). Its recordings are fetched the first time they're named.
   */
  async follow(json) {
    this.followed = json;
    if (!this.node) return;
    const ref = ++this.ref;
    const answer = await this.ask({ type: 'follow', ref, json: encoder.encode(json) }, ref);
    if (!answer.ok) return void this.recordings.set('chart', `The chart couldn't be played: ${decoder.decode(answer.bytes)}`);
    this.recordings.delete('chart');
    for (const id of JSON.parse(decoder.decode(answer.bytes))) {
      if (this.recordings.has(id)) continue;
      this.recordings.set(id, 'loading');
      this.land(id);
    }
  }

  /** `id` fetched, decoded, and handed to the worklet, a piece at a time. */
  land(id) {
    // One at a time: decoding two recordings at once is memory a phone hasn't.
    this.landings = this.landings.then(() => this.fetchAndLand(id)).catch(() => {});
  }

  async fetchAndLand(id) {
    const name = nameOf(id);
    const fail = (why) => this.recordings.set(id, `The recording ${name} ${why}: the piano plays on`);
    let bytes;
    try {
      const url = await this.resolve?.(id);
      if (!url) return fail("isn't here");
      const response = await fetch(url, { credentials: 'same-origin' });
      if (!response.ok) return fail(`couldn't be read (${response.status})`);
      bytes = await response.arrayBuffer();
    } catch (why) {
      return fail(`couldn't be read (${words(why)})`);
    }
    let decoded;
    try {
      decoded = await this.context.decodeAudioData(bytes);
    } catch (why) {
      return fail(`couldn't be decoded (${words(why)})`);
    }
    if (this.closed) return;
    const { numberOfChannels: channels, length: frames } = decoded;
    this.node.port.postMessage({ type: 'media-begin', id: encoder.encode(id), channels, frames });
    for (let channel = 0; channel < channels; channel++) {
      const samples = decoded.getChannelData(channel);
      for (let at = 0; at < frames; at += PIECE) {
        // Copied out of the decoded buffer, then handed over (transferred).
        const piece = samples.slice(at, at + PIECE);
        this.node.port.postMessage({ type: 'media-write', channel, at, samples: piece }, [piece.buffer]);
        // The page's thread is the chart's too: a breath between pieces.
        if ((at / PIECE) % 8 === 7) await new Promise((next) => setTimeout(next, 0));
      }
    }
    const answer = await this.ask({ type: 'media-end', id }, id);
    this.recordings.set(id, answer.ok ? 'ready' : `The recording ${name} didn't land (${decoder.decode(answer.why)}): the piano plays on`);
  }

  mix(piano) {
    this.mixed = piano;
    this.node?.port.postMessage({ type: 'mix', piano });
  }

  /** Play from `seconds` on the song's timeline (a seek, if it plays). */
  play(seconds) {
    this.intent = { playing: true, ref: ++this.ref, from: seconds, started: false };
    this.revive();
    this.node.port.postMessage({ type: 'play', ref: this.intent.ref, seconds });
  }

  stop() {
    this.intent = { ...this.intent, playing: false, ref: ++this.ref };
    this.node?.port.postMessage({ type: 'stop', ref: this.intent.ref });
  }

  /** Seconds on the song's timeline while it plays, else null. */
  position() {
    const { intent, report } = this;
    if (!intent.playing) return null;
    // Until the worklet has taken the press, the playhead is where it was pressed.
    if (!report || report.acked < intent.ref) return intent.from;
    if (!report.playing) {
      // Stopped by itself (its end): where it stopped is the page's to keep.
      if (!intent.started) return intent.from;
      intent.playing = false;
      return null;
    }
    intent.started = true;
    return report.seconds;
  }

  /** Why something isn't heard, if so; the piano's and the recording's. */
  silent() {
    const said = [];
    if (this.piano === 'loading') said.push('The piano is loading');
    else if (this.piano === 'failed') said.push(this.pianoWhy);
    if (this.context.state !== 'running' && this.intent.playing && this.piano !== 'loading') {
      said.push('The sound was stopped by the device: press Play to go on');
    }
    for (const state of this.recordings.values()) {
      if (state === 'loading') said.push('The recording is loading');
      else if (state !== 'ready') said.push(state);
    }
    return said.length ? [...new Set(said)].join('. ') : null;
  }

  /** What was heard since the engine opened (or since `reset` last), loudest sample of each: for a check. */
  levels(reset = false) {
    const heard = { ...this.maxima };
    if (reset) this.maxima = { piano: 0, recording: 0 };
    return { ...heard, reports: this.reports, state: this.context.state, pianoIs: this.piano, playing: this.report?.playing ?? false, seconds: this.report?.seconds ?? 0 };
  }

  /** A context the system stopped (an interruption, a tab hidden) asked to run again. */
  revive() {
    if (this.closed) return;
    if (this.context.state !== 'running') this.context.resume?.().catch(() => {});
  }

  close() {
    this.closed = true;
    document.removeEventListener('visibilitychange', this.visible);
    this.node?.disconnect();
    this.context.close?.().catch(() => {});
    this.said('closed');
  }
}

/** The wasm module, compiled as it streams in (a server that gets its type wrong: from bytes). */
async function compile(url) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url.pathname}: ${response.status}`);
  try {
    return await WebAssembly.compileStreaming(response.clone());
  } catch {
    return WebAssembly.compile(await response.arrayBuffer());
  }
}
