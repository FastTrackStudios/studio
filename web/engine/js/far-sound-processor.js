// The loudspeaker of a song played on another computer: an AudioWorklet that
// runs `far-sound.wasm` (`sound-stream`'s buffer, the one an installed Session
// has in its device's callback). Nothing is resampled or changed: the context
// runs at the song's own rate.
//
// The page (`far-sound.js`) hands it the compiled module, then says:
//   {type: 'player', rate, least, most, catchesUp, begins}  a new one from now on
//   {type: 'buffer', least, most, catchesUp, begins}        longer or shorter
//   {type: 'packet', bytes}                         some of the sound
//   {type: 'tap', ref, frames}                      send back the next frames played
// and hears back {type: 'heard', heard} (Float64Array: `sound_stream::bare`)
// about fifty times a second, and {type: 'tapped', ref, at, samples}.

const HEARD = 15;
const TELLS = 1 / 50;

class FarSound extends AudioWorkletProcessor {
  constructor(options) {
    super();
    this.wasm = new WebAssembly.Instance(options.processorOptions.module, {}).exports;
    this.told = 0;
    this.tap = null;
    this.port.onmessage = ({ data }) => this.message(data);
  }

  message(m) {
    switch (m.type) {
      case 'player':
        this.wasm.player(m.rate, m.least, m.most, m.catchesUp ? 1 : 0, m.begins);
        break;
      case 'buffer':
        this.wasm.buffer(m.least, m.most, m.catchesUp ? 1 : 0, m.begins);
        break;
      case 'packet': {
        const at = this.wasm.inbox(m.bytes.length);
        new Uint8Array(this.wasm.memory.buffer, at, m.bytes.length).set(m.bytes);
        this.wasm.give();
        break;
      }
      case 'tap':
        this.tap = { ref: m.ref, at: currentFrame, samples: new Float32Array(m.frames * 2), full: 0 };
        break;
      default:
    }
  }

  process(_, [[left, right]]) {
    const frames = left.length;
    const at = this.wasm.fill(currentFrame, frames);
    const sound = new Float32Array(this.wasm.memory.buffer, at, frames * 2);
    for (let n = 0; n < frames; n++) {
      left[n] = sound[2 * n];
      if (right) right[n] = sound[2 * n + 1];
    }
    if (this.tap) {
      const { ref, at: from, samples, full } = this.tap;
      const part = sound.subarray(0, Math.min(sound.length, samples.length - full));
      samples.set(part, full);
      this.tap.full += part.length;
      if (this.tap.full === samples.length) {
        this.tap = null;
        this.port.postMessage({ type: 'tapped', ref, at: from, samples }, [samples.buffer]);
      }
    }
    if (currentTime - this.told >= TELLS) {
      this.told = currentTime;
      const heard = new Float64Array(this.wasm.memory.buffer, this.wasm.heard(), HEARD).slice();
      this.port.postMessage({ type: 'heard', heard }, [heard.buffer]);
    }
    return true;
  }
}

registerProcessor('far-sound', FarSound);
