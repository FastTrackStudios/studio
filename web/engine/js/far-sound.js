// What a page plays a song on another computer through. Made inside a press:
// a browser gives sound only then, and WebKit only to a context made or
// resumed there. Session's page drives it (`studio-web-assembly`, `elsewhere`).

/** Fetched and compiled before anyone presses: `ready(base)`. */
let compiled = null;

export function ready(base) {
  compiled ??= WebAssembly.compileStreaming(fetch(`${base}far-sound.wasm`)).catch((why) => {
    compiled = null;
    throw why;
  });
  return compiled.then(() => true);
}

export class FarSound {
  static PRESSES = ['pointerup', 'touchend', 'keydown'];

  /** Sound at `rate` frames a second, the song's own. */
  constructor(base, rate) {
    // Heard with an iPhone's side switch on silent, as music is.
    if (navigator.audioSession) navigator.audioSession.type = 'playback';
    this.context = new AudioContext({ sampleRate: rate, latencyHint: 'interactive' });
    this.said = [];
    this.node = null;
    this.failed = null;
    this.heard = null;
    this.taps = new Map();
    this.awake = null;
    // The browser takes a page's sound (a call, the screen locked): it's asked
    // for again when the page is seen, and in any press, where it always may.
    this.again = () => {
      if (document.visibilityState !== 'visible') return;
      this.resume();
      if (this.keeps) this.stayAwake(true);
    };
    for (const event of FarSound.PRESSES) document.addEventListener(event, this.again, true);
    document.addEventListener('visibilitychange', this.again);
    window.addEventListener('pageshow', this.again);
    navigator.mediaDevices?.addEventListener?.('devicechange', this.again);
    this.context.onstatechange = () => {
      if (this.context.state === 'interrupted' || this.context.state === 'suspended') this.again();
    };
    this.resume();
    this.open(base).catch((why) => {
      this.failed = `${why?.message ?? why}`;
    });
  }

  async open(base) {
    await Promise.all([ready(base), this.context.audioWorklet.addModule(`${base}far-sound-processor.js`)]);
    const node = new AudioWorkletNode(this.context, 'far-sound', {
      numberOfInputs: 0,
      outputChannelCount: [2],
      processorOptions: { module: await compiled },
    });
    node.port.onmessage = ({ data }) => {
      if (data.type === 'heard') this.heard = data.heard;
      else if (data.type === 'tapped') this.taps.get(data.ref)?.(data);
    };
    node.connect(this.context.destination);
    this.node = node;
    for (const [message, moved] of this.said.splice(0)) node.port.postMessage(message, moved);
  }

  say(message, moved = []) {
    if (this.node) this.node.port.postMessage(message, moved);
    // A second or two while it opens; more is a page that will never sound.
    else if (this.said.length < 2000) this.said.push([message, moved]);
  }

  player(rate, least, most, catchesUp, begins) {
    this.heard = null;
    this.say({ type: 'player', rate, least, most, catchesUp, begins });
  }

  buffer(least, most, catchesUp, begins) {
    this.say({ type: 'buffer', least, most, catchesUp, begins });
  }

  packet(bytes) {
    this.say({ type: 'packet', bytes }, [bytes.buffer]);
  }

  get rate() {
    return this.context.sampleRate;
  }

  /** The frame leaving the loudspeaker now. */
  now() {
    const { context } = this;
    const out = context.getOutputTimestamp?.();
    const heard = out?.contextTime > 0
      ? out.contextTime + (performance.now() - out.performanceTime) / 1000
      : context.currentTime - (context.outputLatency || context.baseLatency || 0);
    return Math.max(0, Math.min(heard, context.currentTime)) * context.sampleRate;
  }

  /** Whether the browser gives it sound. */
  get runs() {
    return this.context.state === 'running';
  }

  /** The screen stays on, or may go off again. */
  stayAwake(on) {
    this.keeps = on;
    if (on && !this.awake && navigator.wakeLock) {
      this.awake = navigator.wakeLock.request('screen').then((lock) => {
        lock.addEventListener('release', () => { this.awake = null; });
        if (!this.keeps) lock.release();
        return lock;
      }).catch(() => { this.awake = null; });
    } else if (!on) {
      this.awake?.then?.((lock) => lock?.release());
    }
  }

  resume() {
    if (this.context.state !== 'running') this.context.resume()?.catch?.(() => {});
  }

  close() {
    for (const event of FarSound.PRESSES) document.removeEventListener(event, this.again, true);
    document.removeEventListener('visibilitychange', this.again);
    window.removeEventListener('pageshow', this.again);
    navigator.mediaDevices?.removeEventListener?.('devicechange', this.again);
    this.context.onstatechange = null;
    this.stayAwake(false);
    this.node?.disconnect();
    this.context.close()?.catch?.(() => {});
  }

  /** The next `frames` as they're played: for the tests that compare them. */
  tap(frames) {
    return new Promise((done) => {
      const ref = this.taps.size + 1;
      this.taps.set(ref, done);
      this.say({ type: 'tap', ref, frames });
    });
  }
}
