// A decoder: fetches a media file's bytes by range and decodes them into
// the engine's chunks (interleaved f32 at the engine's rate).
//
// The page runs a few of these. Messages in:
//   {type: 'init', access, rate}  how media is read (see studio-engine.js) and the engine's rate
//   {type: 'access', access}      new media access (newly signed URLs)
//   {type: 'forget', id}          let go of it
//   {type: 'probe', id}           what the file is → {type: 'described', id, channels, frames, sourceRate}
//   {type: 'chunk', id, chunk}    → {type: 'chunk', id, chunk, samples} (samples transferred)
// A failure answers {type: 'failed', id, chunk?, why}.
//
// Formats: WAV (PCM 16/24/32-bit, IEEE float 32/64), its samples read where
// they are in the file; MP3, M4A (AAC), FLAC and Ogg Vorbis through
// `media-decoder.wasm` (the desktop's decoder, fetched for the first such
// file), which decodes the frames a chunk asks for and holds a packet: never
// a whole recording. A file at another rate than the engine's is resampled
// by a windowed sinc (flat to 20 kHz, what it adds 80 dB down), each chunk with
// the frames either side of it, so chunks join without a seam.

export const CHUNK = 16384;

let access = null;
let rate = 48000;
const files = new Map();

const urlOf = (id) => (access.kind === 'http' ? new URL(id, access.base) : access.kind === 'urls' ? access.urls[id] : null);

// How long a request may take (ms): one the network went from under says
// nothing, and what waits for it would for minutes. Failed, it's asked again.
// A whole file, from a server that gives no ranges, has longer.
const LATE = 10000;
const LATE_WHOLE = 60000;

/** What `url` answers, and its bytes; thrown when nothing comes in time. */
async function got(url, headers = {}) {
  const stop = new AbortController();
  let late = setTimeout(() => stop.abort(), LATE);
  try {
    const response = await fetch(url, { headers, signal: stop.signal });
    if (!response.ok) return { response };
    if (response.status !== 206) {
      clearTimeout(late);
      late = setTimeout(() => stop.abort(), LATE_WHOLE);
    }
    return { response, bytes: new Uint8Array(await response.arrayBuffer()) };
  } finally {
    clearTimeout(late);
  }
}

async function range(id, start, end) {
  const url = urlOf(id);
  if (url) {
    const { response, bytes } = await got(url, { Range: `bytes=${start}-${end - 1}` });
    if (!response.ok) throw new Error(`${id}: ${response.status}`);
    // A server that ignores ranges sends the whole file.
    return response.status === 206 ? bytes : bytes.subarray(start, end);
  }
  throw new Error(`no media access of kind ${access.kind}`);
}

// A compressed file's bytes, as the decoder asks for them: in the middle of
// a decode, so read at once (a worker may), a block at a time, the last few
// kept. A server that doesn't say how long the file is has it read whole.
// An MP3 is read through from its start to find a place in it, so what was
// read is kept (16 MB, a long song's whole file), and one read on ahead of
// itself takes several blocks at once.
const BLOCK = 262144;
const KEPT = 64;
const ONWARD = 4;

class Bytes {
  constructor(id) {
    this.id = id;
    this.blocks = new Map();
    this.whole = null;
    this.length = 0;
  }

  async open() {
    if (!urlOf(this.id)) throw new Error(`${this.id}: not to be read now`);
    const { response, bytes } = await got(urlOf(this.id), { Range: `bytes=0-${BLOCK - 1}` });
    if (!response.ok) throw new Error(`${this.id}: ${response.status}`);
    const total = response.status === 206 ? Number((response.headers.get('Content-Range') || '').split('/')[1]) : 0;
    if (total > 0) {
      this.blocks.set(0, bytes);
      this.length = total;
    } else {
      const all = response.status === 206 ? await got(urlOf(this.id)) : { response, bytes };
      if (!all.response.ok) throw new Error(`${this.id}: ${all.response.status}`);
      this.whole = all.bytes;
      this.length = this.whole.length;
    }
    return this;
  }

  block(n) {
    if (!this.blocks.has(n)) {
      const from = n * BLOCK;
      const many = this.blocks.has(n - 1) ? ONWARD : 1;
      const request = new XMLHttpRequest();
      request.open('GET', urlOf(this.id), false);
      request.responseType = 'arraybuffer';
      request.timeout = LATE * (many > 1 ? 2 : 1);
      request.setRequestHeader('Range', `bytes=${from}-${Math.min(this.length, from + many * BLOCK) - 1}`);
      request.send();
      if (request.status !== 206) throw new Error(`${this.id}: ${request.status}`);
      const bytes = new Uint8Array(request.response);
      for (let k = 0; k * BLOCK < bytes.length; k++) this.blocks.set(n + k, bytes.slice(k * BLOCK, (k + 1) * BLOCK));
    }
    const block = this.blocks.get(n);
    // The one used last is the last to go.
    this.blocks.delete(n);
    this.blocks.set(n, block);
    while (this.blocks.size > KEPT) this.blocks.delete(this.blocks.keys().next().value);
    return block;
  }

  /** Up to `into.length` bytes from `offset`, copied into it; how many. */
  read(offset, into) {
    if (this.whole) {
      const bytes = this.whole.subarray(offset, offset + into.length);
      into.set(bytes);
      return bytes.length;
    }
    const at = offset % BLOCK;
    const bytes = this.block(Math.floor(offset / BLOCK)).subarray(at, at + into.length);
    into.set(bytes);
    return bytes.length;
  }
}

let decoding = null;
// The compressed files' bytes, by the number the decoder calls each by.
const opened = new Map();
let number = 0;

function decoder() {
  decoding ??= (async () => {
    const { instance } = await WebAssembly.instantiateStreaming(fetch(new URL('media-decoder.wasm', import.meta.url)), {
      worker: {
        read_at(file, offset, into, len) {
          try {
            return opened.get(file).read(offset, new Uint8Array(instance.exports.memory.buffer, into, len));
          } catch (why) {
            console.warn('a recording is not read:', String(why));
            return -1;
          }
        },
      },
    });
    return instance.exports;
  })();
  // Not to be had now: asked for again with the next file.
  decoding.catch(() => (decoding = null));
  return decoding;
}

async function openCompressed(id) {
  const [exports, bytes] = await Promise.all([decoder(), new Bytes(id).open()]);
  const file = (number += 1);
  opened.set(file, bytes);
  const close = () => {
    exports.close(file);
    opened.delete(file);
  };
  const extension = new TextEncoder().encode(id.split('.').pop().toLowerCase());
  const room = exports.room(extension.length);
  new Uint8Array(exports.memory.buffer, room, extension.length).set(extension);
  const sourceFrames = exports.open(file, bytes.length);
  if (sourceFrames < 0) {
    close();
    throw new Error(`${id}: not a sound file this plays`);
  }
  const channels = exports.channels(file);
  return {
    channels,
    sourceRate: exports.rate(file),
    sourceFrames,
    close,
    source: async (from, until) => {
      const at = exports.read(file, from, until - from);
      if (!at) {
        // Stopped in the middle of a packet, it no longer knows where it is: opened anew for the next.
        forget(id);
        throw new Error(`${id}: its frames from ${from} on can't be read`);
      }
      return new Float32Array(exports.memory.buffer, at, (until - from) * channels).slice();
    },
  };
}

function parseWav(id, bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const tag = (at) => String.fromCharCode(...bytes.subarray(at, at + 4));
  if (tag(0) !== 'RIFF' || tag(8) !== 'WAVE') return null;
  let at = 12;
  let format = null;
  while (at + 8 <= bytes.length) {
    const name = tag(at);
    const size = view.getUint32(at + 4, true);
    if (name === 'fmt ') {
      let code = view.getUint16(at + 8, true);
      const channels = view.getUint16(at + 10, true);
      const sourceRate = view.getUint32(at + 12, true);
      const bits = view.getUint16(at + 22, true);
      if (code === 0xfffe) code = view.getUint16(at + 32, true); // extensible: the sub-format's code
      format = { code, channels, sourceRate, bits };
    } else if (name === 'data') {
      if (!format) throw new Error(`${id}: data before its format`);
      const bytesPerFrame = (format.bits / 8) * format.channels;
      return { ...format, offset: at + 8, bytesPerFrame, sourceFrames: Math.floor(size / bytesPerFrame) };
    }
    at += 8 + size + (size % 2);
  }
  throw new Error(`${id}: no data chunk in its first ${bytes.length} bytes`);
}

async function probe(id) {
  if (!files.has(id)) {
    const file = (async () => {
      const wav = parseWav(id, await range(id, 0, 65536));
      const file = wav ? { ...wav, source: (from, until) => wavFrames(id, wav, from, until) } : await openCompressed(id);
      file.frames = Math.floor((file.sourceFrames * rate) / file.sourceRate);
      return file;
    })();
    files.set(id, file);
    // One that couldn't be read is tried again when it's asked for again.
    file.catch(() => files.get(id) === file && files.delete(id));
  }
  return files.get(id);
}

function forget(id) {
  files.get(id)?.then((file) => file.close?.()).catch(() => {});
  files.delete(id);
}

function decode(file, bytes, frames) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const out = new Float32Array(frames * file.channels);
  const step = file.bits / 8;
  for (let i = 0; i < out.length; i++) {
    const at = i * step;
    if (file.code === 3) out[i] = file.bits === 64 ? view.getFloat64(at, true) : view.getFloat32(at, true);
    else if (file.bits === 16) out[i] = view.getInt16(at, true) / 32768;
    else if (file.bits === 24) out[i] = ((view.getUint8(at) | (view.getUint8(at + 1) << 8) | (view.getInt8(at + 2) << 16))) / 8388608;
    else if (file.bits === 32) out[i] = view.getInt32(at, true) / 2147483648;
    else if (file.bits === 8) out[i] = (view.getUint8(at) - 128) / 128;
  }
  return out;
}

/** The WAV `file`'s frames `from` to `until`, read from where they are. */
async function wavFrames(id, file, from, until) {
  const bytes = await range(id, file.offset + from * file.bytesPerFrame, file.offset + until * file.bytesPerFrame);
  return decode(file, bytes, until - from);
}

async function chunk(id, n) {
  const file = await probe(id);
  const first = n * CHUNK;
  const frames = Math.max(0, Math.min(CHUNK, file.frames - first));
  if (file.sourceRate === rate) return file.source(first, first + frames);
  // Another rate: the source frames this chunk spans, and the filter's reach either side.
  const { up, down, reach, taps } = filterOf(file.sourceRate);
  const from = Math.max(0, Math.floor((first * down) / up) - reach);
  const until = Math.min(file.sourceFrames, Math.ceil(((first + frames) * down) / up) + reach + 1);
  const { channels } = file;
  const source = await file.source(from, until);
  const out = new Float32Array(frames * channels);
  const width = 2 * reach;
  for (let k = 0; k < frames; k++) {
    // Whole numbers, so an hour in is as exact as the start.
    const at = (first + k) * down;
    const row = (at % up) * width;
    const start = Math.floor(at / up) - reach + 1 - from;
    const low = Math.max(0, -start);
    const high = Math.min(width, until - from - start);
    for (let c = 0; c < channels; c++) {
      let sum = 0;
      for (let t = low; t < high; t++) sum += source[(start + t) * channels + c] * taps[row + t];
      out[k * channels + c] = sum;
    }
  }
  return out;
}

const filters = new Map();

/**
 * The filter from `sourceRate` to the engine's: `up` rows, one for each place
 * between two source frames an engine frame falls on, of `2 * reach` taps.
 */
function filterOf(sourceRate) {
  const key = `${sourceRate}>${rate}`;
  if (filters.has(key)) return filters.get(key);
  let [a, b] = [sourceRate, rate];
  while (b) [a, b] = [b, a % b];
  const up = rate / a;
  const down = sourceRate / a;
  // To a lower rate it cuts at that one's half, and is as much longer.
  const cut = Math.min(1, up / down);
  const reach = Math.ceil(32 / cut);
  const width = 2 * reach;
  const taps = new Float32Array(up * width);
  const edge = bessel(9);
  for (let row = 0; row < up; row++) {
    let sum = 0;
    for (let t = 0; t < width; t++) {
      const x = t - reach + 1 - row / up;
      const sinc = x === 0 ? 1 : Math.sin(Math.PI * cut * x) / (Math.PI * cut * x);
      const window = bessel(9 * Math.sqrt(Math.max(0, 1 - (x / reach) ** 2))) / edge;
      sum += taps[row * width + t] = sinc * window;
    }
    // A steady level stays that level, whichever row.
    for (let t = 0; t < width; t++) taps[row * width + t] /= sum;
  }
  const filter = { up, down, reach, taps };
  filters.set(key, filter);
  return filter;
}

/** The modified Bessel function I0, a Kaiser window's shape. */
function bessel(x) {
  let term = 1;
  let sum = 1;
  for (let k = 1; term > sum * 1e-12; k++) sum += term *= (x / (2 * k)) ** 2;
  return sum;
}

self.onmessage = async (event) => {
  const m = event.data;
  try {
    if (m.type === 'init') {
      access = m.access;
      rate = m.rate;
    } else if (m.type === 'access') {
      access = m.access;
    } else if (m.type === 'forget') {
      forget(m.id);
    } else if (m.type === 'probe') {
      const file = await probe(m.id);
      self.postMessage({ type: 'described', id: m.id, channels: file.channels, frames: file.frames, sourceRate: file.sourceRate });
    } else if (m.type === 'chunk') {
      const samples = await chunk(m.id, m.chunk);
      self.postMessage({ type: 'chunk', id: m.id, chunk: m.chunk, samples }, [samples.buffer]);
    }
  } catch (why) {
    self.postMessage({ type: 'failed', id: m.id, chunk: m.chunk, why: String(why) });
  }
};
