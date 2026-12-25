// The rig's AudioWorkletProcessor, 'signal-rig': one live rig (a profile's
// patches) in the web audio engine's graph. The node takes the instrument
// on input 0 (the channel the page picked, 0 by default: a multichannel
// interface comes in whole, `channelInterpretation: 'discrete'`) and gives
// the rig's sound, stereo, on output 0. The interface the web audio engine
// mounts is in docs/web.md ("Signal's processor").
//
// The compiled wasm module comes in processorOptions (no fetch in this
// scope; the page compiled it), so the node is ready when it is made. Messages, each answered
// `{ reply, value | error }` when it carries `reply`:
//   { reply, asset: { path, bytes } }      a file a block names
//   { reply, command: {...} }              a control call (src/command.rs):
//        load, unload, wanted, play, set, bypass, mute, replace, state, heard
//   { reply, stats: true }                 { load, quanta, glitches }
//   { reply, input: { channel } }          which channel of input 0 is the instrument
//   { reply, close: true }                 the rig freed and the processor ended
//   { reply, quiet: bool }                 the rig's output silenced (the round-trip
//                                          measure: a loopback must not feed the rig back)
//
// Also 'signal-probe': the round-trip measure (signal_rig.js, `measure`).

import { SignalModule } from './signal_module.js';

class SignalRigProcessor extends AudioWorkletProcessor {
  constructor(options) {
    super();
    const { wasm } = options.processorOptions;
    this.rig = SignalModule.create(wasm, sampleRate, 128);
    this.silence = new Float32Array(128);
    this.scratch = [new Float32Array(128), new Float32Array(128)];
    this.channel = 0;
    this.quiet = false;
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
      else if (msg.close) {
        if (!this.closed) this.rig.command('unload');
        value = this.closed = true;
      } else if (msg.input) value = this.channel = Math.max(0, msg.input.channel | 0);
      else if (msg.quiet !== undefined) value = this.quiet = Boolean(msg.quiet);
    } catch (e) {
      error = String(e?.message ?? e);
    }
    if (msg.reply !== undefined) this.port.postMessage(error === undefined ? { reply: msg.reply, value: value ?? null } : { reply: msg.reply, error });
  }

  process(inputs, outputs) {
    if (this.closed) return false;
    const out = outputs[0];
    if (!out || out.length === 0) return true;
    // A quantum skipped is a dropout the player heard.
    if (this.lastFrame >= 0 && currentFrame !== this.lastFrame + 128) this.glitches++;
    this.lastFrame = currentFrame;
    const channels = inputs[0] ?? [];
    // The channel picked; the first when the input has fewer (a stream that
    // came in with fewer channels than asked for).
    const input = channels[this.channel] ?? channels[0] ?? this.silence;
    const left = out[0];
    const right = out[1] || this.scratch[1];
    const t0 = this.clock();
    this.rig.process(input, left, right);
    this.windowMs += this.clock() - t0;
    if (this.quiet) {
      left.fill(0);
      right.fill(0);
    }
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

// The round-trip measure: a short burst played out, and what the input
// heard from the frame it was played, recorded. The page finds the burst
// in the recording (signal_rig.js `findDelay`): the delay is the whole
// trip, output and input, in frames of this context.
//
// processorOptions: { burst: Float32Array, channel, clicks, gap, record }
// (gap and record in frames). Posts { click, emitted, recorded } per click,
// then { done: true }.
class SignalProbeProcessor extends AudioWorkletProcessor {
  constructor(options) {
    super();
    const { burst, channel = 0, clicks = 5, gap = sampleRate / 2, record = sampleRate / 2 } = options.processorOptions;
    this.burst = burst;
    this.channel = channel;
    this.clicks = clicks;
    this.gap = Math.max(gap | 0, record | 0);
    this.record = record | 0;
    this.click = 0;
    // The first burst after a short settle (the input's first quanta may be silence).
    this.next = currentFrame + Math.round(sampleRate / 4);
    this.recording = null;
    this.done = false;
  }

  process(inputs, outputs) {
    if (this.done) return false;
    const out = outputs[0];
    const channels = inputs[0] ?? [];
    const input = channels[this.channel] ?? channels[0];
    const frames = out[0]?.length ?? 128;
    // Start a click when its frame falls in this quantum.
    if (!this.recording && this.click < this.clicks && currentFrame + frames > this.next) {
      this.recording = { emitted: this.next, buffer: new Float32Array(this.record), at: 0 };
      this.next += this.gap;
    }
    const r = this.recording;
    for (let i = 0; i < frames; i++) {
      const frame = currentFrame + i;
      let sample = 0;
      if (r) {
        const k = frame - r.emitted;
        if (k >= 0 && k < this.burst.length) sample = this.burst[k];
        if (k >= 0 && r.at < r.buffer.length) r.buffer[r.at++] = input ? input[i] : 0;
      }
      for (const channel of out) channel[i] = sample;
    }
    if (r && r.at === r.buffer.length) {
      this.port.postMessage({ click: this.click, emitted: r.emitted, recorded: r.buffer }, [r.buffer.buffer]);
      this.recording = null;
      if (++this.click === this.clicks) {
        this.done = true;
        this.port.postMessage({ done: true });
      }
    }
    return true;
  }
}

registerProcessor('signal-probe', SignalProbeProcessor);
