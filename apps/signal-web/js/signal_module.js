// The rig's wasm module (signal_web.wasm), instantiated from its bytes:
// the same wrapper in the AudioWorkletGlobalScope (signal_processor.js),
// on the page, and under node (the null tests). No fetch, no TextDecoder,
// no dynamic import: the worklet's scope has none of them.
//
// The module's few imports are wasm-bindgen's, brought in by crates the
// rig's DSP never calls into (studio-utils' web-sys, uuid's js feature);
// each is stubbed, and one that is called throws, naming itself.

const utf8 = (text) => {
  // TextEncoder is missing in Safari's worklet scope: UTF-8 by hand.
  const out = [];
  for (const ch of text) {
    let c = ch.codePointAt(0);
    if (c < 0x80) out.push(c);
    else if (c < 0x800) out.push(0xc0 | (c >> 6), 0x80 | (c & 63));
    else if (c < 0x10000) out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
    else out.push(0xf0 | (c >> 18), 0x80 | ((c >> 12) & 63), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
  }
  return new Uint8Array(out);
};

const fromUtf8 = (bytes) => {
  let s = '';
  for (let i = 0; i < bytes.length; ) {
    const b = bytes[i++];
    let c;
    if (b < 0x80) c = b;
    else if (b < 0xe0) c = ((b & 31) << 6) | (bytes[i++] & 63);
    else if (b < 0xf0) c = ((b & 15) << 12) | ((bytes[i++] & 63) << 6) | (bytes[i++] & 63);
    else c = ((b & 7) << 18) | ((bytes[i++] & 63) << 12) | ((bytes[i++] & 63) << 6) | (bytes[i++] & 63);
    s += String.fromCodePoint(c);
  }
  return s;
};

function stubs(module) {
  const imports = {};
  for (const { module: from, name, kind } of WebAssembly.Module.imports(module)) {
    if (kind !== 'function') throw new Error(`signal_web.wasm imports a ${kind} (${from}.${name}): rebuild without it`);
    imports[from] ??= {};
    imports[from][name] = name === '__wbindgen_describe' ? () => {} : () => { throw new Error(`signal_web.wasm called ${name}: not here`); };
  }
  return imports;
}

export class SignalModule {
  // `wasm`: the compiled module (the page compiles it once and hands it
  // over), or the .wasm's bytes.
  static create(wasm, rate, maxFrames = 128) {
    const module = wasm instanceof WebAssembly.Module ? wasm : new WebAssembly.Module(wasm);
    const instance = new WebAssembly.Instance(module, stubs(module));
    return new SignalModule(instance.exports, rate, maxFrames);
  }

  constructor(exports, rate, maxFrames) {
    this.x = exports;
    this.maxFrames = maxFrames;
    this.x.sig_init(rate, maxFrames);
    this.views();
  }

  // The buffers' views: made again whenever memory grows (a load does).
  views() {
    const memory = this.x.memory.buffer;
    if (this.memory === memory) return;
    this.memory = memory;
    const at = (n) => new Float32Array(memory, this.x.sig_buffer(n), this.maxFrames);
    [this.input, this.left, this.right] = [at(0), at(1), at(2)];
  }

  write(bytes) {
    const ptr = this.x.sig_alloc(bytes.length);
    new Uint8Array(this.x.memory.buffer, ptr, bytes.length).set(bytes);
    return ptr;
  }

  // A file a block names (a capture, an IR), as fetched.
  asset(path, bytes) {
    const name = utf8(path);
    const data = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
    const p = this.write(name);
    const b = this.write(data);
    this.x.sig_asset(p, name.length, b, data.length);
    this.x.sig_free(p, name.length);
    this.x.sig_free(b, data.length);
    this.views();
  }

  // A control call ({ play: 'clean/clean' }, …): its reply, or it throws why not.
  command(command) {
    const text = utf8(JSON.stringify(command));
    const p = this.write(text);
    const ok = this.x.sig_command(p, text.length);
    this.x.sig_free(p, text.length);
    this.views();
    const reply = JSON.parse(fromUtf8(new Uint8Array(this.x.memory.buffer, this.x.sig_reply(), this.x.sig_reply_len())));
    if (!ok) throw new Error(reply.error);
    return reply;
  }

  // One block: `input` (mono) through the rig into `left` and `right`.
  process(input, left, right) {
    const frames = Math.min(input.length, this.maxFrames);
    this.views();
    this.input.set(frames === input.length ? input : input.subarray(0, frames));
    this.x.sig_process(frames);
    left.set(this.left.subarray(0, frames));
    right.set(this.right.subarray(0, frames));
  }
}
