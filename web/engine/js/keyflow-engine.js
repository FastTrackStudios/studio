// Keyflow's sound, from the page: starts the worklet, fetches the piano and
// the song's recording, and plays what the chart says.
//
//   const context = new AudioContext();            // made in the press that plays
//   context.resume();
//   const engine = await KeyflowEngine.open({ context, resolve: async (id) => url });
//   engine.follow(followJson);                     // keyflow-playback's Follow, as JSON
//   engine.mix(0.5);
//   engine.play(12.5);                             // from 12.5 s on the song's timeline
//   engine.strike(new Uint8Array([60, 64]));      // heard for a moment, while nothing plays
//   engine.position();                             // seconds while it plays, else null
//   engine.silent();                               // why something isn't heard, else null
//
// Nothing is fetched until `open`, which the app calls at the first press of
// Play: this module, the worklet, the wasm module (~4 MB) and the piano (a
// `.signalpack`), both named by their hash in `sound.json`, so a browser may
// keep them for good;
// then, when a chart names one, its recording through `resolve` (the app's
// way from the id the chart names to a URL: a signed Drive URL, or a plain
// one). A recording is read whole and decoded by the browser
// (`decodeAudioData`: wav, mp3, m4a/aac, flac, ogg, at the context's rate),
// then landed in the worklet a second at a time; it plays from the worklet's
// memory, so nothing the page does (engraving a chart) can make it stutter.

const PIECE = 48000;
/** How long the device may hold the sound (ms) before what played counts as stopped. */
const HALT = 3000;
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
    this.recordingsHeld = 0;
    this.maxima = { piano: 0, recording: 0, click: 0 };
    this.intent = { playing: false, ref: 0, from: 0, started: false };
    this.pending = new Map();
    this.ref = 0;
    this.followed = null;
    this.mixed = null;
    this.closed = false;
    this.landings = Promise.resolve();
    this.loadPiano = null;
    // A press of Play while the piano loads: its chart starts when the piano is in.
    this.held = null;
    // Charts on their way to the worklet, not answered yet: Play waits for them too.
    this.following = 0;
    // The device holds the sound (a call, another app): since when, and
    // whether it held it so long that what played is stopped.
    this.heldSince = null;
    this.halted = false;
    globalThis.keyflowEngine = this;
    this.said('opening');
    // A tab shown again, a call over: a context the system stopped goes on
    // when it's asked to (a press; a browser may refuse otherwise).
    context.addEventListener?.('statechange', () => this.revive());
    this.visible = () => {
      this.heldSince = null;
      if (document.visibilityState === 'visible') this.revive();
    };
    document.addEventListener('visibilitychange', this.visible);
  }

  /** The app's root says what the engine is: opening, open, failed, closed. */
  said(state) {
    document.documentElement.setAttribute('data-keyflow-sound', state);
  }

  async start(base, reportEvery) {
    try {
      const url = (name) => new URL(name, base);
      const manifest = await fetch(url('sound.json'));
      if (!manifest.ok) throw new Error(`sound.json: ${manifest.status}`);
      const files = await manifest.json();
      // The piano's bytes fetch while the module compiles.
      const piano = fetchBytes(url(files.piano));
      piano.catch(() => {}); // said below, once there is a worklet to go on without it
      const [module] = await Promise.all([
        compile(url(files.module)),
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
      this.loadPiano = (fetching) => {
        this.piano = 'loading';
        fetching.then(
          (bytes) => this.node.port.postMessage({ type: 'piano', bytes }, [bytes]),
          (why) => this.pianoFailed(`The piano isn't here: ${words(why)}. Press Play to try again`),
        );
      };
      this.retryPiano = () => this.loadPiano(fetchBytes(url(files.piano)));
      this.loadPiano(piano);
      if (this.followed !== null) this.follow(this.followed);
      if (this.mixed !== null) this.mix(this.mixed);
      this.revive();
    } catch (why) {
      this.said('failed');
      this.pianoFailed(`Keyflow's sound didn't start: ${words(why)}`);
      // The next press makes a context of its own; a browser allows only a few.
      this.closed = true;
      document.removeEventListener('visibilitychange', this.visible);
      this.context.close?.().catch(() => {});
      throw why;
    }
  }

  pianoFailed(why) {
    this.piano = 'failed';
    this.pianoWhy = why;
    this.release();
  }

  async pianoReady() {
    this.piano = 'ready';
    this.readyAt = performance.now();
    if (this.held) await this.settled();
    if (!this.following) this.release();
  }

  /**
   * The context's clock back at the pace of the world's. Decoding the piano
   * holds the worklet's thread for a second, and then it renders what it
   * missed in a burst: what was played into that would be raced through unheard.
   */
  async settled() {
    let steady = 0;
    let before = [this.context.currentTime, performance.now()];
    for (const end = performance.now() + 2000; steady < 3 && performance.now() < end; ) {
      await new Promise((next) => setTimeout(next, 40));
      const now = [this.context.currentTime, performance.now()];
      const pace = ((now[0] - before[0]) * 1000) / (now[1] - before[1]);
      steady = pace > 0.5 && pace < 1.6 ? steady + 1 : 0;
      before = now;
    }
  }

  /** What was pressed while the piano loaded, played now (with it, or without if it failed). */
  release() {
    const held = this.held;
    this.held = null;
    if (held) this.node?.port.postMessage({ type: 'play', ...held });
  }

  fromEngine(m) {
    switch (m.type) {
      case 'report': {
        this.report = { seconds: m.numbers[0], playing: m.numbers[1] === 1, frames: m.numbers[2], acked: m.acked };
        this.maxima.piano = Math.max(this.maxima.piano, m.numbers[3]);
        this.maxima.recording = Math.max(this.maxima.recording, m.numbers[4]);
        this.maxima.click = Math.max(this.maxima.click, m.numbers[7]);
        this.recordingsHeld = m.numbers[6];
        this.reports += 1;
        if (m.numbers[5] === 1 && this.piano === 'loading') this.pianoReady();
        break;
      }
      case 'piano':
        if (m.ok) this.pianoReady();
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
   * playhead carry on). Its recordings are fetched the first time they're
   * named, and let go when a chart that doesn't name them is followed: one is
   * a hundred megabytes decoded, and what was wrong with it isn't this chart's.
   */
  async follow(json) {
    this.followed = json;
    if (!this.node) return;
    const named = new Set(JSON.parse(json).references.map((recording) => recording.media));
    for (const id of this.recordings.keys()) if (!named.has(id)) this.recordings.delete(id);
    const ref = ++this.ref;
    this.following += 1;
    const answer = await this.ask({ type: 'follow', ref, json: encoder.encode(json) }, ref);
    // Play pressed meanwhile waits for the samples its notes needed.
    if (answer.decoded && this.held) await this.settled();
    this.following -= 1;
    if (!this.following && this.piano !== 'loading') this.release();
    if (!answer.ok) return void this.recordings.set('chart', `The chart couldn't be played: ${decoder.decode(answer.bytes)}`);
    // Another chart followed meanwhile: its own answer says what it wants.
    if (this.followed !== json) return;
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
    // Its chart gone before its turn, or it landed already.
    const wanted = () => !this.closed && this.recordings.get(id) === 'loading';
    if (!wanted()) return;
    const fail = (why) => void (wanted() && this.recordings.set(id, `The recording ${name} ${why}: the piano plays on`));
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
    if (!wanted()) return;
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
    if (wanted()) this.recordings.set(id, answer.ok ? 'ready' : `The recording ${name} didn't land (${decoder.decode(answer.why)}): the piano plays on`);
  }

  mix(piano) {
    this.mixed = piano;
    this.node?.port.postMessage({ type: 'mix', piano });
  }

  /**
   * Play from `seconds` on the song's timeline (a seek, if it plays). While
   * the piano loads the playhead waits, so the first bars aren't lost; what
   * couldn't be fetched before is tried again.
   */
  play(seconds) {
    this.intent = { playing: true, ref: ++this.ref, from: seconds, started: false };
    this.heldSince = null;
    this.halted = false;
    this.revive();
    if (this.piano === 'failed') this.retryPiano?.();
    for (const [id, state] of this.recordings) {
      if (id === 'chart' || state === 'loading' || state === 'ready') continue;
      this.recordings.set(id, 'loading');
      this.land(id);
    }
    const play = { ref: this.intent.ref, seconds };
    // Held already: the piano is in, its clock settling; or a chart is on its
    // way, its notes' samples being decoded.
    if (this.piano === 'loading' || this.held || this.following) this.held = play;
    else this.node.port.postMessage({ type: 'play', ...play });
  }

  /**
   * `pitches` (a Uint8Array) heard for a moment: a note just written, a chord
   * pressed. Only with the piano in and nothing playing or about to: it opens,
   * fetches and waits for nothing.
   */
  strike(pitches) {
    if (!this.node || this.piano !== 'ready' || this.intent.playing) return;
    this.revive();
    this.node.port.postMessage({ type: 'strike', pitches });
  }

  stop() {
    this.held = null;
    this.halted = false;
    this.intent = { ...this.intent, playing: false, ref: ++this.ref };
    this.node?.port.postMessage({ type: 'stop', ref: this.intent.ref });
  }

  /** Seconds on the song's timeline while it plays, else null. */
  position() {
    const { intent, report } = this;
    if (!intent.playing) return null;
    if (this.taken()) {
      // Play is pressed to go on, so it isn't playing: the page keeps the place.
      this.stop();
      this.halted = true;
      return null;
    }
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

  /** The device waits to give the sound: nothing plays, though it should. */
  waiting() {
    return this.context.state !== 'running' && this.intent.playing && this.piano !== 'loading';
  }

  /** It has waited too long, with the page in view (out of view, a phone always holds it). */
  taken() {
    if (!this.waiting() || document.visibilityState !== 'visible') {
      this.heldSince = null;
      return false;
    }
    this.heldSince ??= performance.now();
    return performance.now() - this.heldSince > HALT;
  }

  /** Why something isn't heard, if so; the piano's and the recording's. */
  silent() {
    const said = [];
    if (this.piano === 'loading') said.push('The piano is loading');
    else if (this.piano === 'failed') said.push(this.pianoWhy);
    if (this.halted) said.push('The sound was stopped by the device: press Play to go on');
    else if (this.waiting()) said.push('Waiting for the sound');
    for (const state of this.recordings.values()) {
      if (state === 'loading') said.push('The recording is loading');
      else if (state !== 'ready') said.push(state);
    }
    return said.length ? [...new Set(said)].join('. ') : null;
  }

  /** What was heard since the engine opened (or since `reset` last), loudest sample of each: for a check. */
  levels(reset = false) {
    const heard = { ...this.maxima };
    if (reset) this.maxima = { piano: 0, recording: 0, click: 0 };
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

async function fetchBytes(url) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url.pathname.split('/').pop()}: ${response.status}`);
  return response.arrayBuffer();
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
