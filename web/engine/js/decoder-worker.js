// A decoder: fetches a media file's bytes by range and decodes them into
// the engine's chunks (interleaved f32 at the engine's rate).
//
// The page runs a few of these. Messages in:
//   {type: 'init', access, rate}  how media is read (see studio-engine.js) and the engine's rate
//   {type: 'access', access}      new media access (newly signed URLs)
//   {type: 'probe', id}           what the file is → {type: 'described', id, channels, frames, sourceRate}
//   {type: 'chunk', id, chunk}    → {type: 'chunk', id, chunk, samples} (samples transferred)
// A failure answers {type: 'failed', id, chunk?, why}.
//
// Formats: WAV (PCM 16/24/32-bit, IEEE float 32/64). A file at another
// rate than the engine's is resampled linearly, each chunk with the frames
// either side of it, so chunks join without a seam. Compressed proxies
// (Opus, FLAC) are next: WebCodecs' AudioDecoder where there is one.

export const CHUNK = 16384;

let access = null;
let rate = 48000;
const files = new Map();

async function range(id, start, end) {
  const url = access.kind === 'http' ? new URL(id, access.base) : access.kind === 'urls' ? access.urls[id] : null;
  if (url) {
    const response = await fetch(url, { headers: { Range: `bytes=${start}-${end - 1}` } });
    if (!response.ok) throw new Error(`${id}: ${response.status}`);
    const bytes = new Uint8Array(await response.arrayBuffer());
    // A server that ignores ranges sends the whole file.
    return response.status === 206 ? bytes : bytes.subarray(start, end);
  }
  throw new Error(`no media access of kind ${access.kind}`);
}

function parseWav(id, bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const tag = (at) => String.fromCharCode(...bytes.subarray(at, at + 4));
  if (tag(0) !== 'RIFF' || tag(8) !== 'WAVE') throw new Error(`${id}: not a WAV file`);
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
    files.set(id, (async () => {
      const file = parseWav(id, await range(id, 0, 65536));
      file.frames = Math.floor((file.sourceFrames * rate) / file.sourceRate);
      return file;
    })());
  }
  return files.get(id);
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

async function chunk(id, n) {
  const file = await probe(id);
  const first = n * CHUNK;
  const frames = Math.max(0, Math.min(CHUNK, file.frames - first));
  if (file.sourceRate === rate) {
    const bytes = await range(id, file.offset + first * file.bytesPerFrame, file.offset + (first + frames) * file.bytesPerFrame);
    return decode(file, bytes, frames);
  }
  // Another rate: the source frames this chunk spans, one either side.
  const ratio = file.sourceRate / rate;
  const from = Math.max(0, Math.floor(first * ratio) - 1);
  const until = Math.min(file.sourceFrames, Math.ceil((first + frames) * ratio) + 2);
  const bytes = await range(id, file.offset + from * file.bytesPerFrame, file.offset + until * file.bytesPerFrame);
  const source = decode(file, bytes, until - from);
  const out = new Float32Array(frames * file.channels);
  const last = until - from - 1;
  for (let k = 0; k < frames; k++) {
    const x = (first + k) * ratio - from;
    const i = Math.min(Math.floor(x), last);
    const j = Math.min(i + 1, last);
    const t = x - i;
    for (let c = 0; c < file.channels; c++) {
      out[k * file.channels + c] = source[i * file.channels + c] * (1 - t) + source[j * file.channels + c] * t;
    }
  }
  return out;
}

self.onmessage = async (event) => {
  const m = event.data;
  try {
    if (m.type === 'init') {
      access = m.access;
      rate = m.rate;
    } else if (m.type === 'access') {
      access = m.access;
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
