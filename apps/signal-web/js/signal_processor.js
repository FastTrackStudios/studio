// The rig's AudioWorkletProcessor, 'signal-rig': one live rig (a profile's
// patches) in the web audio engine's graph. The node takes the instrument
// on input 0 (mono: its first channel) and gives the rig's sound, stereo,
// on output 0. The interface the web audio engine mounts is in docs/web.md
// ("Signal's processor").
//
// The compiled wasm module comes in processorOptions (no fetch in this
// scope; the page compiled it), so the node is ready when it is made. Messages, each answered
// `{ reply, value | error }` when it carries `reply`:
//   { reply, asset: { path, bytes } }      a file a block names
//   { reply, command: {...} }              a control call (src/command.rs):
//        load, unload, wanted, play, set, bypass, mute, replace, state, heard
//   { reply, stats: true }                 { load, quanta, glitches, peak }

import { SignalModule } from './signal_module.js';

class SignalRigProcessor extends AudioWorkletProcessor {
  constructor(options) {
    super();
    const { wasm } = options.processorOptions;
    this.rig = SignalModule.create(wasm, sampleRate, 128);
    this.silence = new Float32Array(128);
    this.scratch = [new Float32Array(128), new Float32Array(128)];
    // Render load: time in process over the audio time it covered, per
    // window of 375 quanta (1 s at 48 kHz). Date.now is all this scope has
    // in Safari and Firefox (no performance); 1 ms steps average out.
    this.clock = globalThis.performance ? () => performance.now() : () => Date.now();
    this.windowMs = 0;
    this.windowQuanta = 0;
    this.load = 0;
    this.quanta = 0;
    this.glitches = 0;
    this.lastFrame = -1;
    this.port.onmessage = (e) => this.handle(e.data);
  }

  handle(msg) {
    let value;
    let error;
    try {
      if (msg.asset) value = this.rig.asset(msg.asset.path, msg.asset.bytes);
      else if (msg.command) value = this.rig.command(msg.command);
      else if (msg.stats) value = { load: this.load, quanta: this.quanta, glitches: this.glitches };
    } catch (e) {
      error = String(e?.message ?? e);
    }
    if (msg.reply !== undefined) this.port.postMessage(error === undefined ? { reply: msg.reply, value: value ?? null } : { reply: msg.reply, error });
  }

  process(inputs, outputs) {
    const out = outputs[0];
    if (!out || out.length === 0) return true;
    // A quantum skipped is a dropout the player heard.
    if (this.lastFrame >= 0 && currentFrame !== this.lastFrame + 128) this.glitches++;
    this.lastFrame = currentFrame;
    const input = inputs[0] && inputs[0][0] ? inputs[0][0] : this.silence;
    const left = out[0];
    const right = out[1] || this.scratch[1];
    const t0 = this.clock();
    this.rig.process(input, left, right);
    this.windowMs += this.clock() - t0;
    this.quanta++;
    if (++this.windowQuanta === 375) {
      this.load = this.windowMs / ((375 * 128 / sampleRate) * 1000);
      this.windowMs = 0;
      this.windowQuanta = 0;
    }
    return true;
  }
}

registerProcessor('signal-rig', SignalRigProcessor);
