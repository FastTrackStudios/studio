// The browser rig, page side: the 'signal-rig' worklet node in an audio
// context (the web audio engine's, or one of its own), the instrument in,
// the rig's files fetched, and the rig's control calls.
//
//   const rig = await SignalRig.create({ base: '/signal/', context });
//   await rig.useInput('mic');                 // getUserMedia, the audio interface
//   await rig.load(profile, (path) => fetch(driveUrl(path)).then(r => r.arrayBuffer()));
//   await rig.command({ play: 'drive/drive' });
//   rig.latency();                             // { baseMs, outputMs, inputMs (guess), totalMs }
//
// Nothing loads until create() (Signal's tab opened); a rig only on load().

export class SignalRig {
  static async create({ base = './', context, latencyHint = 'interactive', connect = true } = {}) {
    const rig = new SignalRig();
    rig.ctx = context ?? new AudioContext({ latencyHint });
    const bytes = await (await fetch(base + 'signal_web.wasm')).arrayBuffer();
    rig.module = await WebAssembly.compile(bytes);
    await rig.ctx.audioWorklet.addModule(base + 'signal_processor.js');
    rig.node = new AudioWorkletNode(rig.ctx, 'signal-rig', {
      numberOfInputs: 1,
      numberOfOutputs: 1,
      outputChannelCount: [2],
      channelCount: 1,
      channelCountMode: 'explicit',
      processorOptions: { wasm: rig.module },
    });
    if (connect) rig.node.connect(rig.ctx.destination);
    rig.pending = new Map();
    rig.next = 1;
    rig.node.port.onmessage = (e) => {
      const { reply, value, error } = e.data;
      const waiting = rig.pending.get(reply);
      if (!waiting) return;
      rig.pending.delete(reply);
      error === undefined ? waiting.resolve(value) : waiting.reject(new Error(error));
    };
    return rig;
  }

  ask(msg, transfer = []) {
    const reply = this.next++;
    return new Promise((resolve, reject) => {
      this.pending.set(reply, { resolve, reject });
      this.node.port.postMessage({ ...msg, reply }, transfer);
    });
  }

  command(command) {
    return this.ask({ command });
  }

  // The instrument: 'mic' (the audio interface's first input, every voice
  // processing off), or any AudioNode (a fixture, a track).
  async useInput(source) {
    this.input?.disconnect();
    if (source === 'mic') {
      this.stream = await navigator.mediaDevices.getUserMedia({
        audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false, channelCount: 1, latency: 0 },
      });
      source = this.ctx.createMediaStreamSource(this.stream);
    }
    this.input = source;
    source.connect(this.node);
    if (this.ctx.state !== 'running') await this.ctx.resume();
  }

  // Load `rig` (a profile or patches): each file its blocks name fetched
  // by `fetchBytes(path)` and handed over, then built in the worklet.
  async load(rig, fetchBytes) {
    const paths = await this.command({ wanted: { rig } });
    for (const path of paths) {
      const bytes = await fetchBytes(path);
      if (bytes) await this.ask({ asset: { path, bytes } }, [bytes]);
    }
    return this.command({ load: { rig } });
  }

  unload() {
    return this.command('unload');
  }

  stats() {
    return this.ask({ stats: true });
  }

  // What the player hears late by: the context's own (its quantum and
  // the output device's), plus the input's, which no browser reports (the
  // track's settings say what was asked for, at best).
  latency() {
    const baseMs = (this.ctx.baseLatency ?? 0) * 1000;
    const outputMs = (this.ctx.outputLatency ?? 0) * 1000;
    const settings = this.stream?.getAudioTracks()[0]?.getSettings?.() ?? {};
    const inputMs = (settings.latency ?? 0) * 1000;
    return { baseMs, outputMs, inputMs, totalMs: baseMs + outputMs + inputMs };
  }
}
