// The web engine's AudioWorklet: runs `studio-web-engine.wasm` (the
// rewrite's playback graph) one render quantum at a time.
//
// The page hands it the compiled module (processorOptions.module), then
// talks over the port:
//   {type: 'describe', id, channels, frames, sourceRate}  a media file
//   {type: 'forget', id}                                  nothing plays it any more
//   {type: 'land', id, chunk, samples}                    a decoded chunk
//   {type: 'command', ref, json}                          a Command, as JSON
//   {type: 'instrument', ref, name, pack}                 an instrument's `.signalpack`, bytes
//   {type: 'ping', ref}                                   answered once what came before is done
//   {type: 'tap', ref, frames}                            send back the next frames played
// and hears back {type: 'wants', list}, {type: 'instruments', list} (those the
// project's tracks play and it hasn't, each named once), {type: 'report', report},
// {type: 'done', ref, refused}, {type: 'tapped', ref, left, right}.
//
// With processorOptions.state (a SharedArrayBuffer, when the page is
// cross-origin isolated), it also writes [seconds, playing, frames,
// underruns, peak L, peak R] there with each report (every `reportEvery`
// blocks), for a playhead drawn at the display's rate without a message.

// The worklet's scope has no TextEncoder/TextDecoder in every browser.
function utf8(text) {
  const out = [];
  for (const ch of text) {
    let c = ch.codePointAt(0);
    if (c < 0x80) out.push(c);
    else if (c < 0x800) out.push(0xc0 | (c >> 6), 0x80 | (c & 63));
    else if (c < 0x10000) out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
    else out.push(0xf0 | (c >> 18), 0x80 | ((c >> 12) & 63), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
  }
  return Uint8Array.from(out);
}

function text(bytes) {
  let out = '';
  for (let i = 0; i < bytes.length; ) {
    const b = bytes[i++];
    let c = b;
    if (b >= 0xf0) c = ((b & 7) << 18) | ((bytes[i++] & 63) << 12) | ((bytes[i++] & 63) << 6) | (bytes[i++] & 63);
    else if (b >= 0xe0) c = ((b & 15) << 12) | ((bytes[i++] & 63) << 6) | (bytes[i++] & 63);
    else if (b >= 0xc0) c = ((b & 31) << 6) | (bytes[i++] & 63);
    out += String.fromCodePoint(c);
  }
  return out;
}

// The engine's input channels (`INPUT_CHANNELS` in the crate).
const INPUT_CHANNELS = 8;

// The sampler's crates know a browser's storage (they are the page's too),
// so the module declares imports the engine never calls: each is something
// that says so, if it ever is.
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

class StudioEngineProcessor extends AudioWorkletProcessor {
  constructor(options) {
    super();
    this.heard = new Array(INPUT_CHANNELS).fill(true);
    const { module, state, reportEvery = 8 } = options.processorOptions;
    this.wasm = new WebAssembly.Instance(module, browserless(module)).exports;
    if (this.wasm.start(sampleRate) !== 0) throw new Error(`the engine didn't start: ${this.read()}`);
    this.state = state ? new Float64Array(state) : null;
    this.reportEvery = reportEvery;
    this.blocks = 0;
    this.tap = null;
    this.asked = new Set();
    this.port.onmessage = (event) => this.message(event.data);
  }

  bytes(ptr, len) {
    return new Uint8Array(this.wasm.memory.buffer, ptr, len);
  }

  write(bytes) {
    this.bytes(this.wasm.inbox(bytes.length), bytes.length).set(bytes);
  }

  read() {
    const len = this.wasm.outbox_len();
    return text(this.bytes(this.wasm.outbox(), len));
  }

  flushWants() {
    if (this.wasm.wants() > 2) this.port.postMessage({ type: 'wants', list: JSON.parse(this.read()) });
  }

  flushInstruments() {
    if (this.wasm.wants_instruments() <= 2) return;
    const list = JSON.parse(this.read()).filter((name) => !this.asked.has(name));
    list.forEach((name) => this.asked.add(name));
    if (list.length) this.port.postMessage({ type: 'instruments', list });
  }

  message(m) {
    switch (m.type) {
      case 'describe':
        this.write(utf8(m.id));
        this.wasm.describe(m.channels, m.frames, m.sourceRate);
        this.flushWants();
        break;
      case 'forget':
        this.write(utf8(m.id));
        this.wasm.forget();
        break;
      // Everything asked before it has been done.
      case 'ping':
        this.flushWants();
        this.port.postMessage({ type: 'done', ref: m.ref, refused: null });
        break;
      case 'land': {
        const id = utf8(m.id);
        const at = Math.ceil((4 + id.length) / 4) * 4;
        const samples = new Uint8Array(m.samples.buffer, m.samples.byteOffset, m.samples.byteLength);
        const ptr = this.wasm.inbox(at + samples.length);
        const inbox = this.bytes(ptr, at + samples.length);
        new DataView(inbox.buffer, ptr, 4).setUint32(0, id.length, true);
        inbox.set(id, 4);
        inbox.set(samples, at);
        this.wasm.land(m.chunk);
        this.flushWants();
        break;
      }
      case 'command': {
        this.write(utf8(m.json));
        const refused = this.wasm.command() === 0 ? null : JSON.parse(this.read() || 'null');
        this.port.postMessage({ type: 'done', ref: m.ref, refused });
        this.flushWants();
        this.flushInstruments();
        break;
      }
      case 'instrument': {
        const name = utf8(m.name);
        const ptr = this.wasm.inbox(4 + name.length + m.pack.length);
        const inbox = this.bytes(ptr, 4 + name.length + m.pack.length);
        new DataView(inbox.buffer, ptr, 4).setUint32(0, name.length, true);
        inbox.set(name, 4);
        inbox.set(m.pack, 4 + name.length);
        const refused = this.wasm.instrument() === 0 ? null : JSON.parse(this.read() || 'null');
        this.port.postMessage({ type: 'done', ref: m.ref, refused });
        break;
      }
      case 'tap':
        this.tap = { ref: m.ref, left: new Float32Array(m.frames), right: new Float32Array(m.frames), at: 0 };
        break;
    }
  }

  process(inputs, outputs) {
    const out = outputs[0];
    const frames = out[0].length;
    // The page's sound (a Signal rig, a microphone), each input channel
    // into the engine's; a track armed on that channel hears it. With
    // nothing connected the channels are empty (or silent): zeros then.
    const input = inputs[0] ?? [];
    for (let channel = 0; channel < INPUT_CHANNELS; channel++) {
      const into = new Float32Array(this.wasm.memory.buffer, this.wasm.input(channel), frames);
      const from = input[channel];
      if (from && from.length === frames) into.set(from);
      else if (this.heard[channel]) into.fill(0);
      this.heard[channel] = Boolean(from);
    }
    // The engine's clock is the context's: a ping stamped with the
    // context's time is in it.
    if (this.blocks === 0) this.wasm.clock_at(currentFrame);
    this.wasm.render(frames);
    const memory = this.wasm.memory.buffer;
    const left = new Float32Array(memory, this.wasm.left(), frames);
    const right = new Float32Array(memory, this.wasm.right(), frames);
    out[0].set(left);
    if (out[1]) out[1].set(right);
    const tap = this.tap;
    if (tap) {
      const n = Math.min(frames, tap.left.length - tap.at);
      tap.left.set(left.subarray(0, n), tap.at);
      tap.right.set(right.subarray(0, n), tap.at);
      tap.at += n;
      if (tap.at === tap.left.length) {
        this.port.postMessage({ type: 'tapped', ref: tap.ref, left: tap.left, right: tap.right }, [tap.left.buffer, tap.right.buffer]);
        this.tap = null;
      }
    }
    this.blocks += 1;
    if (this.blocks % 4 === 0) this.flushWants();
    if (this.blocks % this.reportEvery === 0) {
      this.wasm.report();
      const report = JSON.parse(this.read());
      if (this.state) {
        const s = this.state;
        s[0] = report.seconds;
        s[1] = report.transport.playing ? 1 : 0;
        s[2] = report.frames;
        s[3] = report.underruns;
        s[4] = report.master.peak_left;
        s[5] = report.master.peak_right;
      }
      this.port.postMessage({ type: 'report', report });
    }
    return true;
  }
}

registerProcessor('studio-engine', StudioEngineProcessor);
