// Keyflow's sound, from the page: the browser's playback engine
// (`studio-engine.js`, the graph Session plays) given a song, with the song's
// chart on a piano beside its tracks.
//
//   const context = new AudioContext();            // made in the press that plays
//   context.resume();
//   const engine = await KeyflowEngine.open({ context, resolve: async (id) => url });
//   engine.follow(toldJson);                       // the page's `Told`, as JSON
//   engine.play(12.5);                             // from 12.5 s on the song's timeline
//   engine.strike(new Uint8Array([60, 64]));       // heard for a moment, while nothing plays
//   engine.position();                             // seconds while it plays, else null
//   engine.silent();                               // why something isn't heard, else null
//
// Nothing is fetched until `open`, which the app calls at the first press of
// Play: the scripts, the engine's module and the piano (a `.signalpack`), both
// named by their hash in `sound.json`, so a browser may keep them for good;
// then a song's recordings through `resolve` (the app's way from a
// recording's id to a URL). They are streamed: read and decoded a piece at a
// time ahead of the playhead, never whole.

import { StudioEngine } from './studio-engine.js';

/** What the chart's piano is called between the page (`playback::PIANO`) and the engine. */
const PIANO = 'piano.signalpack';
/** How long after a song's end what it left ringing is waited for, seconds. */
const RING_OUT = 1.5;
/** The longest Play waits for the recordings' first pieces, ms. */
const PATIENCE = 1500;
/** How long the device may hold the sound (ms) before what played counts as stopped. */
const HALT = 3000;
/** What the clock's pace is judged over, ms: some buffers, whose steps it goes in (43 ms is a common one). */
const PACE = 120;

const words = (why) => (why && why.message) || String(why);
const nameOf = (id) => id.split('/').pop() || id;
const pause = (ms) => new Promise((next) => setTimeout(next, ms));

/** Recordings by their id, each a URL asked of the app when it's needed. */
class Resolved {
  constructor(resolve, trouble) {
    this.resolve = resolve;
    this.trouble = trouble;
    this.urls = {};
  }

  /** `id`'s URL asked for, or asked for again: a signed one runs out. */
  async renew(id) {
    const url = await this.resolve?.(id);
    if (!url) throw new Error("isn't here");
    this.urls[id] = new URL(url, location.href).href;
  }

  access() {
    return { kind: 'urls', urls: this.urls };
  }
}

export class KeyflowEngine {
  /**
   * Start the engine on `context` (an AudioContext made, and resumed, in
   * the press: a browser lets audio start from one). `dist` is where this
   * module and the others are served from.
   */
  static async open({ context, resolve = null, dist = new URL('.', import.meta.url), reportEvery = 8 }) {
    const engine = new KeyflowEngine(context, resolve);
    await engine.start(new URL(dist, location.href), reportEvery);
    return engine;
  }

  constructor(context, resolve) {
    this.context = context;
    this.media = new Resolved(resolve, (id, why) => this.trouble(id, why));
    this.studio = null;
    this.piano = 'loading';
    this.pianoWhy = null;
    // Recordings by id: 'loading', 'ready', or why not.
    this.recordings = new Map();
    this.report = null;
    this.reports = 0;
    this.maxima = { piano: 0, recording: 0 };
    // The last press: where from, and whether the engine has taken it.
    this.intent = { playing: false, from: 0, taken: false, started: false };
    this.told = null;
    // The song it was told whole last.
    this.song = null;
    // What the engine is told, one after the other.
    this.telling = Promise.resolve();
    this.closed = false;
    // Something was decoded since the clock was last seen at its pace.
    this.unsettled = true;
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
      this.pack = url(files.piano);
      // The piano's bytes fetch while the module compiles.
      this.fetching = fetchBytes(this.pack);
      this.fetching.catch(() => {}); // said when the engine asks for it
      this.studio = await StudioEngine.open({
        context: this.context,
        media: this.media,
        instrument: (name) => (name === PIANO ? this.bytes() : null),
        brought: (name, why) => name === PIANO && this.pianoIs(why),
        module: url(files.module),
        dist: base,
        workers: 1,
        reportEvery,
      });
      this.studio.onReport((report) => this.heard(report));
      this.said('open');
      this.tell(() => this.studio.command({ keep_pitch: true }));
      this.revive();
    } catch (why) {
      this.said('failed');
      this.pianoIs(`Keyflow's sound didn't start: ${words(why)}`);
      // The next press makes a context of its own; a browser allows only a few.
      this.close();
      this.said('failed');
      throw why;
    }
  }

  /** The piano's bytes: those already on their way, or fetched again. */
  bytes() {
    const fetching = this.fetching ?? fetchBytes(this.pack);
    this.fetching = null;
    return fetching;
  }

  pianoIs(why) {
    this.piano = why ? 'failed' : 'ready';
    this.pianoWhy = why ? `The piano didn't load: ${why}. Press Play to try again` : null;
    if (!why) this.readyAt = performance.now();
    this.unsettled = true;
    this.pianoKnown?.();
  }

  /** `what` once everything told before it is done; a refusal is said in the console. */
  tell(what) {
    this.telling = this.telling.then(async () => {
      if (this.closed) return;
      const refused = await what();
      if (refused) console.warn('keyflow: the engine refused', refused);
    }).catch((why) => console.warn('keyflow:', why));
    return this.telling;
  }

  /**
   * Play what `json` says from now on (a chart changed: the notes under the
   * playhead carry on): the page's `Told`. With no
   * `song` it is the one before, changed by its `edits`.
   */
  follow(json) {
    const { song, edits, ...told } = JSON.parse(json);
    if (song || edits.length) this.unsettled = true;
    this.told = told;
    const command = (each) => this.studio.command(each);
    const transport = (action) => command({ transport: action });
    if (song) {
      this.song = song;
      this.tell(() => command({ load: song }));
    }
    for (const edit of edits) this.tell(() => command({ project: edit }));
    this.tell(() => transport({ action: 'set_play_rate', rate: told.speed }));
    this.tell(() => command({ count_in: told.click ? null : told.count_in }));
    this.tell(() => transport({ action: 'set_metronome', on: told.click || told.counts }));
    if (told.looped) {
      const [start, end] = told.looped;
      this.tell(() => transport({ action: 'set_loop_range', start, end }));
    }
    this.tell(() => transport({ action: 'set_looping', on: told.looped !== null }));
    this.gather(told.media);
  }

  /** The recordings the song plays, those not here yet asked for; others forgotten. */
  gather(media) {
    for (const id of [...this.recordings.keys()].filter((id) => !media.includes(id))) {
      this.recordings.delete(id);
      // After the edits that take it out of the song, unless it's back by then.
      this.tell(() => void (this.recordings.has(id) || this.studio.forget(id)));
    }
    for (const id of media) {
      if (this.recordings.get(id) === 'loading' || this.recordings.get(id) === 'ready') continue;
      this.recordings.set(id, 'loading');
      this.bring(id);
    }
  }

  /** `id` found and probed; the engine asks for its sound a piece at a time. */
  async bring(id) {
    try {
      await this.media.renew(id);
      await this.studio.found(id);
      this.trouble(id, null);
    } catch (why) {
      this.trouble(id, words(why));
    }
  }

  /** Why `id` isn't heard; `null`, it is. */
  trouble(id, why) {
    // Its song gone meanwhile: what was wrong with it isn't this song's.
    if (!this.recordings.has(id)) return;
    this.recordings.set(id, why ? `The recording ${nameOf(id)} couldn't be played (${why}): the rest plays on` : 'ready');
  }

  /** What was pressed last; whatever waited for the press before it goes on, and finds it isn't wanted. */
  press(intent) {
    this.intent = intent;
    this.heldSince = null;
    this.halted = false;
    this.pressed?.();
    this.another = new Promise((another) => (this.pressed = another));
  }

  /**
   * Play from `seconds` on the song's timeline (a seek, if it plays). While
   * the piano loads the playhead waits, so the first bars aren't lost; what
   * is pressed last is what plays.
   */
  play(seconds) {
    const intent = { playing: true, from: seconds, taken: false, started: false };
    const playing = this.intent.playing && this.intent.taken;
    this.press(intent);
    this.revive();
    if (this.piano === 'failed') {
      this.piano = 'loading';
      this.studio.bring(PIANO);
    }
    this.gather([...this.recordings.keys()]);
    const wanted = () => this.intent === intent;
    const { another } = this;
    // Waited for beside what is told, not in its way: an edit, or Stop, is done meanwhile.
    const ready = async () => {
      if (this.piano === 'loading') await Promise.race([new Promise((known) => (this.pianoKnown = known)), another]);
      if (!wanted()) return;
      // Pieces of the recordings at that place, asked for as it's sought.
      await this.tell(() => (wanted() ? this.studio.seek(seconds) : null));
      const here = this.recordingsKnown(wanted).then(() => this.studio.settled());
      // Playing, it's a seek: the sound goes on from there as its pieces come.
      if (!playing) await Promise.race([here, pause(PATIENCE), another]);
      await this.settled(wanted);
      await this.tell(async () => {
        if (!wanted()) return null;
        const no = await this.studio.play();
        intent.taken = true;
        return no;
      });
    };
    ready().catch((why) => console.warn('keyflow:', why));
  }

  async recordingsKnown(wanted) {
    while (wanted() && [...this.recordings.values()].includes('loading')) await pause(20);
  }

  /**
   * The context's clock back at the pace of the world's. Decoding what the
   * piano plays holds the worklet's thread, and then it renders what it missed in
   * a burst: what was played into that would be raced through unheard.
   * With nothing decoded since it was last so, there is nothing to wait for.
   */
  async settled(wanted) {
    const now = () => [this.context.currentTime, performance.now()];
    const seen = [now()];
    let steady = 0;
    for (const end = performance.now() + 2000; this.unsettled && wanted() && performance.now() < end; ) {
      await pause(25);
      const last = now();
      seen.push(last);
      while (last[1] - seen[1][1] >= PACE) seen.shift();
      if (last[1] - seen[0][1] < PACE) continue;
      const pace = ((last[0] - seen[0][0]) * 1000) / (last[1] - seen[0][1]);
      steady = pace > 0.5 && pace < 1.6 ? steady + 1 : 0;
      if (steady === 2) this.unsettled = false;
    }
  }

  /**
   * `pitches` (a Uint8Array) heard for a moment: a note just written, a chord
   * pressed. Only with the piano in and nothing playing or about to: it opens,
   * fetches and waits for nothing.
   */
  strike(pitches) {
    if (!this.studio || this.piano !== 'ready' || this.intent.playing) return;
    this.revive();
    this.studio.command({ strike: [...pitches] });
  }

  stop() {
    this.press({ ...this.intent, playing: false });
    // At once, not after what is being told.
    this.studio?.stop();
  }

  heard(report) {
    this.reports += 1;
    this.report = report;
    const { intent, maxima, told } = this;
    const loudest = (levels) => Math.max(levels.peak_left, levels.peak_right);
    // The piano is the track the song hasn't: its id is past any of the song's.
    let [piano, recording] = [0, 0];
    for (const [id, levels] of Object.entries(report.tracks)) {
      if (Number(id) > 2 ** 52) piano = Math.max(piano, loudest(levels));
      else recording = Math.max(recording, loudest(levels));
    }
    maxima.piano = Math.max(maxima.piano, piano);
    maxima.recording = Math.max(maxima.recording, recording);
    if (!intent.taken || !intent.playing) return;
    if (report.transport.playing) intent.started = true;
    // Stopped by itself: where it stopped is the page's to keep.
    else if (intent.started) intent.playing = false;
    if (intent.playing && !told.looped && report.seconds >= told.ends + RING_OUT) this.stop();
  }

  /** Seconds on the song's timeline while it plays, else null. */
  position() {
    const { intent, report } = this;
    if (!intent.playing) return null;
    if (this.withheld()) {
      // Play is pressed to go on, so it isn't playing: the page keeps the place.
      this.stop();
      this.halted = true;
      return null;
    }
    // Until the engine plays, the playhead is where it was pressed.
    return intent.started ? report.seconds : intent.from;
  }

  /** The device waits to give the sound: nothing plays, though it should. */
  waiting() {
    return this.context.state !== 'running' && this.intent.playing && this.piano !== 'loading';
  }

  /** It has waited too long, with the page in view (out of view, a phone always holds it). */
  withheld() {
    if (!this.waiting() || document.visibilityState !== 'visible') {
      this.heldSince = null;
      return false;
    }
    this.heldSince ??= performance.now();
    return performance.now() - this.heldSince > HALT;
  }

  /** Why something isn't heard, if so; the piano's and the recordings'. */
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
    if (reset) this.maxima = { piano: 0, recording: 0 };
    const { report } = this;
    return { ...heard, reports: this.reports, state: this.context.state, pianoIs: this.piano, playing: report?.transport.playing ?? false, seconds: report?.seconds ?? 0 };
  }

  /** A context the system stopped (an interruption, a tab hidden) asked to run again. */
  revive() {
    if (this.closed) return;
    if (this.context.state !== 'running') this.context.resume?.().catch(() => {});
  }

  close() {
    this.closed = true;
    document.removeEventListener('visibilitychange', this.visible);
    this.studio?.close();
    this.context.close?.().catch(() => {});
    this.said('closed');
  }
}

async function fetchBytes(url) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url.pathname.split('/').pop()}: ${response.status}`);
  return new Uint8Array(await response.arrayBuffer());
}
