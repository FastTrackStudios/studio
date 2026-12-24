// Keyflow's AudioWorklet: runs `keyflow-web-engine.wasm` (the desktop's
// chain: the transport, the chart's MIDI, the sampler's piano, the
// recordings, mixed) one render quantum at a time.
//
// The page (keyflow-engine.js) hands it the compiled module
// (processorOptions.module), then talks over the port. Text is the page's to
// encode and decode: this scope has no TextEncoder in every browser, so what
// comes in as text is bytes, and what goes out is bytes.
//   in   {type: 'piano', bytes}                  the .signalpack, transferred
//   in   {type: 'follow', ref, json}             a Follow, as UTF-8 JSON bytes
//   in   {type: 'media-begin', id, channels, frames}   id as UTF-8 bytes
//   in   {type: 'media-write', channel, at, samples}   a Float32Array piece
//   in   {type: 'media-end', id}
//   in   {type: 'strike', pitches}               a Uint8Array: heard for a moment
//   in   {type: 'play', ref, seconds} {type: 'stop'} {type: 'mix', piano}
//   out  {type: 'ready'}                         the engine started
//   out  {type: 'piano', ok, why}                why: UTF-8 bytes
//   out  {type: 'followed', ref, ok, bytes, decoded}   the media still to come (JSON), or
//        why; how many of the piano's samples were decoded for it (some ms each)
//   out  {type: 'media', id, ok, why}
//   out  {type: 'report', numbers, acked}        every `reportEvery` blocks:
//        [seconds, playing, frames, piano peak, recording peak, piano state, recordings]
//        `acked` is the last play whose effect is in `numbers` (two blocks on).

// The sampler's crates link wasm-bindgen's glue (studio-utils names web-sys
// for pages), so the module declares imports the engine never calls: the
// worklet has no page to call. Each is a function that says so if it's ever
// reached, which would be a bug, not a feature.
function browserless(module) {
  const imports = {};
  for (const { module: from, name, kind } of WebAssembly.Module.imports(module)) {
    if (kind !== 'function') throw new Error(`the engine's module wants ${from}.${name} (${kind}), which a worklet can't give`);
    (imports[from] ??= {})[name] = () => {
      throw new Error(`the engine called ${from}.${name}: a worklet has no page`);
    };
  }
  return imports;
}

// The piano is decoded as its notes are needed. The keys often played are
// decoded ahead while nothing sounds, one sample every so many quanta, from
// this many after a chart or the piano came: Play may be waiting for the clock.
const AHEAD_EVERY = 32;
const AHEAD_AFTER = 400;

class KeyflowProcessor extends AudioWorkletProcessor {
  constructor(options) {
    super();
    const { module, reportEvery = 8 } = options.processorOptions;
    this.wasm = new WebAssembly.Instance(module, browserless(module)).exports;
    this.reportEvery = reportEvery;
    this.blocks = 0;
    this.ahead = Infinity;
    this.playing = { ref: 0, from: 0 };
    this.acked = 0;
    this.memory = null;
    this.sides = null;
    this.started = this.wasm.start(sampleRate) === 0;
    this.port.onmessage = (event) => this.message(event.data);
    this.port.postMessage({ type: 'ready', started: this.started });
  }

  bytes(ptr, len) {
    return new Uint8Array(this.wasm.memory.buffer, ptr, len);
  }

  write(bytes) {
    this.bytes(this.wasm.inbox(bytes.length), bytes.length).set(bytes);
  }

  // What the engine left in the outbox, copied out.
  read() {
    return this.bytes(this.wasm.outbox(), this.wasm.outbox_len()).slice();
  }

  message(m) {
    switch (m.type) {
      case 'piano': {
        this.write(new Uint8Array(m.bytes));
        const ok = this.wasm.piano() === 0;
        this.ahead = this.blocks + AHEAD_AFTER;
        this.port.postMessage({ type: 'piano', ok, why: ok ? null : this.read() });
        break;
      }
      case 'follow': {
        this.write(m.json);
        const ok = this.wasm.follow() === 0;
        this.port.postMessage({ type: 'followed', ref: m.ref, ok, bytes: this.read(), decoded: ok ? this.wasm.decoded() : 0 });
        this.ahead = this.blocks + AHEAD_AFTER;
        break;
      }
      case 'media-begin':
        this.write(m.id);
        this.wasm.media_begin(m.channels, m.frames);
        this.landing = { failed: null };
        break;
      case 'media-write':
        this.write(new Uint8Array(m.samples.buffer, m.samples.byteOffset, m.samples.byteLength));
        if (this.wasm.media_write(m.channel, m.at, m.samples.length) !== 0 && this.landing) this.landing.failed = this.read();
        break;
      case 'media-end': {
        const failed = this.landing?.failed ?? null;
        const ok = !failed && this.wasm.media_end() === 0;
        this.landing = null;
        this.port.postMessage({ type: 'media', id: m.id, ok, why: failed ?? (ok ? null : this.read()) });
        break;
      }
      case 'play':
        this.wasm.play(m.seconds);
        this.playing = { ref: m.ref, at: this.blocks };
        break;
      case 'stop':
        this.wasm.stop();
        this.playing = { ref: m.ref ?? this.playing.ref, at: this.blocks };
        break;
      case 'strike':
        this.write(m.pitches);
        this.wasm.strike();
        break;
      case 'mix':
        this.wasm.mix(m.piano);
        break;
    }
  }

  // Views of the block's samples, made again only when the module's memory grew.
  views(frames) {
    const buffer = this.wasm.memory.buffer;
    if (buffer !== this.memory || !this.sides) {
      this.memory = buffer;
      this.sides = [new Float32Array(buffer, this.wasm.left(), 1024), new Float32Array(buffer, this.wasm.right(), 1024)];
    }
    return this.sides;
  }

  process(inputs, outputs) {
    const out = outputs[0];
    const frames = out[0].length;
    if (!this.started) return true;
    this.wasm.render(frames);
    const [left, right] = this.views(frames);
    out[0].set(left.subarray(0, frames));
    if (out[1]) out[1].set(right.subarray(0, frames));
    this.blocks += 1;
    if (this.blocks >= this.ahead) this.ahead = this.wasm.decode_ahead() ? this.blocks + AHEAD_EVERY : Infinity;
    // Two blocks after a play or stop, the transport has taken it.
    if (this.playing.ref > this.acked && this.blocks >= this.playing.at + 2) this.acked = this.playing.ref;
    if (this.blocks % this.reportEvery === 0) {
      const numbers = new Float64Array(this.wasm.memory.buffer, this.wasm.report(), 8).slice();
      this.port.postMessage({ type: 'report', numbers, acked: this.acked });
    }
    return true;
  }
}

registerProcessor('keyflow-engine', KeyflowProcessor);
