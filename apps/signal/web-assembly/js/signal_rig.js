// The browser rig, page side: the 'signal-rig' worklet node in an audio
// context (the web audio engine's, or one of its own made for the lowest
// latency the browser allows), the instrument in (a device and a channel
// of it), the output device, the rig's files fetched, the rig's control
// calls, and the round-trip measure.
//
//   const rig = await SignalRig.create({ base: '/signal/' });   // the saved input opened first
//   await rig.useInput();                      // the saved choice, or { deviceId, channel }
//   await rig.load(profile, (path) => fetch(driveUrl(path)).then(r => r.arrayBuffer()));
//   await rig.command({ play: 'drive/drive' });
//   await rig.measure();                       // the round trip through a loopback, ms
//   rig.latency();                             // { baseMs, outputMs, measuredMs, … }
//
// Nothing loads until create() (Signal's tab opened); a rig only on load().
//
// The choices (input device, its channel, output device) are remembered in
// this browser (localStorage 'signal.audio'), by device id and by label:
// a browser may give a device a new id in a new session.

const STORE = 'signal.audio';

/** The choice remembered: `{ input: { deviceId, label, channel }, output: { deviceId, label } }`. */
export function savedChoice(storage = globalThis.localStorage) {
  try {
    const saved = JSON.parse(storage?.getItem(STORE) ?? 'null');
    return { input: saved?.input ?? null, output: saved?.output ?? null };
  } catch {
    return { input: null, output: null };
  }
}

function saveChoice(choice, storage = globalThis.localStorage) {
  try {
    storage?.setItem(STORE, JSON.stringify(choice));
  } catch {
    // Private windows and blocked storage: the choice lasts this page.
  }
}

/** The device of `devices` the choice names: by id, else by label (ids change between sessions). */
export function chosenDevice(devices, choice) {
  if (!choice) return null;
  // 'default' is whichever the system has now, not the one that was chosen.
  const label = choice.label?.replace(/^(Default|Communications) - /, '');
  if (choice.deviceId === 'default' && label) return devices.find((d) => d.deviceId !== 'default' && d.label === label) ?? null;
  return devices.find((d) => d.deviceId === choice.deviceId) ?? devices.find((d) => choice.label && d.label === choice.label) ?? null;
}

/**
 * getUserMedia's audio constraints for an instrument: the device, as many
 * channels as it has (so a channel past the first two can be picked), and
 * every voice processing off (a guitar is otherwise gated and compressed).
 */
export function inputConstraints(deviceId, channels = 32) {
  const audio = {
    echoCancellation: false,
    noiseSuppression: false,
    autoGainControl: false,
    // Chrome's own names for the same (older versions read only these).
    googEchoCancellation: false,
    googNoiseSuppression: false,
    googAutoGainControl: false,
    googHighpassFilter: false,
    channelCount: { ideal: channels },
    latency: { ideal: 0 },
  };
  if (deviceId) audio.deviceId = { exact: deviceId };
  return { audio, video: false };
}

/**
 * The channel to play from: `wanted` (0-based) when the stream came in with
 * it, else the first, with a note saying why.
 */
export function channelPlan(wanted, got) {
  const channel = Math.max(0, wanted | 0);
  if (channel < got) return { channel, note: null };
  return {
    channel: 0,
    note: `This browser gave ${got} channel${got === 1 ? '' : 's'} of this device, not ${channel + 1}: playing channel 1. Route the instrument to a source of its own (a 1-channel device) to pick it.`,
  };
}

/** A burst for the round-trip measure: `n` samples of Hann-windowed noise, the same every time. */
export function makeBurst(n = 96, amplitude = 0.5) {
  const burst = new Float32Array(n);
  let seed = 0x2545f491;
  for (let i = 0; i < n; i++) {
    seed ^= seed << 13;
    seed ^= seed >>> 17;
    seed ^= seed << 5;
    const noise = ((seed >>> 0) / 0xffffffff) * 2 - 1;
    const hann = 0.5 - 0.5 * Math.cos((2 * Math.PI * (i + 0.5)) / n);
    burst[i] = amplitude * noise * hann;
  }
  return burst;
}

/**
 * Where `burst` is in `recorded`: the lag of the cross-correlation's peak
 * (either polarity), and how alike they are there (0..1, the normalised
 * correlation: below about 0.3 the burst wasn't heard).
 */
export function findDelay(recorded, burst) {
  const n = burst.length;
  let burstEnergy = 0;
  for (let k = 0; k < n; k++) burstEnergy += burst[k] * burst[k];
  // The recording's energy over each window of n, kept running.
  let window = 0;
  for (let k = 0; k < n && k < recorded.length; k++) window += recorded[k] * recorded[k];
  let best = { frames: -1, confidence: 0 };
  for (let lag = 0; lag + n <= recorded.length; lag++) {
    if (lag > 0) window += recorded[lag + n - 1] ** 2 - recorded[lag - 1] ** 2;
    if (window <= 1e-12) continue;
    let sum = 0;
    for (let k = 0; k < n; k++) sum += burst[k] * recorded[lag + k];
    const confidence = Math.abs(sum) / Math.sqrt(burstEnergy * window);
    if (confidence > best.confidence) best = { frames: lag, confidence };
  }
  return best;
}

/** The clicks' delays (frames) as ms at `rate`: the median, and the spread. */
export function summarize(delays, rate) {
  const heard = delays.filter((d) => d >= 0).sort((a, b) => a - b);
  if (heard.length === 0) return null;
  const ms = (frames) => (frames / rate) * 1000;
  const median = heard[Math.floor(heard.length / 2)];
  return { ms: ms(median), minMs: ms(heard[0]), maxMs: ms(heard[heard.length - 1]), frames: median, clicks: heard.length };
}

/** A new context, as quick as the browser allows: the smallest latency hint, the device's own rate. */
function quickContext({ latencyHint, sampleRate, sinkId }) {
  const options = { latencyHint };
  if (sampleRate) options.sampleRate = sampleRate;
  if (sinkId && 'setSinkId' in AudioContext.prototype) options.sinkId = sinkId;
  try {
    return new AudioContext(options);
  } catch {
    // A browser that takes no number for the hint, or not that rate, or not that sink.
    try {
      return new AudioContext({ latencyHint: 'interactive', ...(sampleRate ? { sampleRate } : {}) });
    } catch {
      return new AudioContext({ latencyHint: 'interactive' });
    }
  }
}

/** iPadOS and iPhone: play and record at once (Safari 17+'s Audio Session API). */
function playAndRecord() {
  try {
    if (navigator.audioSession && navigator.audioSession.type !== 'play-and-record') navigator.audioSession.type = 'play-and-record';
  } catch {
    // Not settable here: the system's default session.
  }
}

/** The input remembered isn't plugged in: nothing else is played in its place. */
export class MissingInput extends Error {
  constructor(label) {
    super(`${label || 'The input chosen'} isn't plugged in: plug it in, or choose another input.`);
  }
}

export class SignalRig {
  /**
   * The rig's node, in `context` (the engine's), or in a context of its own:
   * the remembered input opened first (its rate is the context's: no
   * resampling between the interface and the rig), the remembered output.
   * `latencyHint`: 0 asks for the smallest buffer the browser has.
   */
  static async create({ base = './', context, latencyHint = 0, sampleRate, connect = true, openInput = true } = {}) {
    const rig = new SignalRig();
    rig.choice = savedChoice();
    rig.note = null;
    rig.measured = null;
    if (!context && openInput) {
      // The input before the context: getUserMedia's permission, and the device's rate.
      await rig.openStream(rig.choice.input).catch(() => {});
    }
    const rate = sampleRate ?? rig.stream?.getAudioTracks()[0]?.getSettings?.().sampleRate;
    rig.ctx = context ?? quickContext({ latencyHint, sampleRate: rate, sinkId: rig.choice.output?.deviceId });
    rig.own = !context;
    try {
      const bytes = await (await fetch(base + 'signal_web.wasm')).arrayBuffer();
      rig.module = await WebAssembly.compile(bytes);
      await rig.ctx.audioWorklet.addModule(base + 'signal_processor.js');
    } catch (why) {
      rig.stream?.getTracks().forEach((track) => track.stop());
      if (rig.own) await rig.ctx.close();
      throw why;
    }
    rig.node = new AudioWorkletNode(rig.ctx, 'signal-rig', {
      numberOfInputs: 1,
      numberOfOutputs: 1,
      outputChannelCount: [2],
      channelCount: 1,
      channelCountMode: 'explicit',
      channelInterpretation: 'discrete',
      processorOptions: { wasm: rig.module },
    });
    rig.listen();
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

  /**
   * The audio devices: `{ inputs, outputs }`, each `{ deviceId, label }`.
   * Labels are empty until the page may use the microphone (a Load).
   * `outputs` is empty where the context can't choose (no `setSinkId`).
   */
  static async devices() {
    const all = await navigator.mediaDevices.enumerateDevices();
    const pick = (kind) => all.filter((d) => d.kind === kind && d.deviceId !== 'communications').map((d) => ({ deviceId: d.deviceId, label: d.label }));
    const outputs = 'setSinkId' in AudioContext.prototype ? pick('audiooutput') : [];
    return { inputs: pick('audioinput'), outputs };
  }

  /** The input come back, the context stopped under it (a call, the lid closed): played on. */
  listen() {
    this.heard = new AbortController();
    const { signal } = this.heard;
    navigator.mediaDevices?.addEventListener('devicechange', () => this.comeBack(), { signal });
    if (!this.own) return;
    const wake = () => {
      if (!signal.aborted && this.ctx.state !== 'running' && this.ctx.state !== 'closed') this.ctx.resume().catch(() => {});
    };
    this.ctx.addEventListener('statechange', wake, { signal });
    globalThis.document?.addEventListener('visibilitychange', wake, { signal });
  }

  /** The remembered input opened again, when it went away and is back. */
  async comeBack() {
    const away = () => !this.heard.signal.aborted && this.wasMic && this.stream?.getAudioTracks()[0]?.readyState !== 'live';
    // One plug says several changes, the first before the input is listed.
    this.again = true;
    if (this.coming) return;
    this.coming = true;
    while (this.again && away()) {
      this.again = false;
      // Not yet: the next change of devices tries again.
      await this.inTurn(() => (away() ? this.openInput() : null)).catch(() => {});
    }
    this.coming = false;
  }

  /** One change of the input at a time, in the order they were asked for. */
  inTurn(change) {
    const turn = (this.turn ?? Promise.resolve()).then(change);
    this.turn = turn.catch(() => {});
    return turn;
  }

  ask(msg, transfer = []) {
    if (this.ended) return Promise.reject(new Error('the rig was closed'));
    const reply = this.next++;
    return new Promise((resolve, reject) => {
      this.pending.set(reply, { resolve, reject });
      this.node.port.postMessage({ ...msg, reply }, transfer);
    });
  }

  command(command) {
    return this.ask({ command });
  }

  /** getUserMedia for the device `choice` names (none: the system's default), every channel it gives. */
  async openStream(choice) {
    playAndRecord();
    // An id from an earlier session may be stale: find the device by its label.
    const inputs = async () => (await navigator.mediaDevices.enumerateDevices().catch(() => [])).filter((d) => d.kind === 'audioinput');
    const gone = (why) => why?.name === 'OverconstrainedError' || why?.name === 'NotFoundError';
    const open = (id) => navigator.mediaDevices.getUserMedia(inputConstraints(id));
    let stream;
    if (!choice?.deviceId) {
      stream = await open(undefined);
    } else {
      const known = await inputs();
      try {
        const one = chosenDevice(known, choice)?.deviceId;
        if (!one && choice.deviceId === 'default' && choice.label && known.some((d) => d.label)) throw new MissingInput(choice.label);
        stream = await open(one ?? choice.deviceId);
      } catch (why) {
        if (!gone(why)) throw why;
        // The labels are hidden until the page may listen: once it may, the
        // device is found by its own, or it isn't there. The default input
        // is never played instead: a laptop's microphone into a loud amp.
        let found = null;
        if (choice.label && !known.some((d) => d.label)) {
          const asked = await open(undefined);
          found = chosenDevice(await inputs(), { ...choice, deviceId: 'default' });
          asked.getTracks().forEach((track) => track.stop());
        }
        if (!found) throw new MissingInput(choice.label);
        stream = await open(found.deviceId);
      }
    }
    if (this.heard?.signal.aborted) {
      stream.getTracks().forEach((track) => track.stop());
      throw new Error('the rig was closed');
    }
    this.stream?.getTracks().forEach((track) => track.stop());
    this.stream = stream;
    return stream;
  }

  /**
   * The instrument: `{ deviceId, channel }` (channel 0-based; omitted: the
   * remembered choice, else the default device's first channel), `'mic'`
   * (the same as omitted), or any AudioNode (a fixture, a track).
   * Resolves to `latency()`, whose `note` says when the channel couldn't be
   * had, or the remembered device isn't plugged in (heard once it is). An
   * input that won't open leaves the one there playing.
   */
  useInput(source) {
    return this.inTurn(() => this.openInput(source));
  }

  async openInput(source) {
    const picked = source && source !== 'mic';
    if (!source || source === 'mic' || source.deviceId !== undefined || source.channel !== undefined) {
      const wanted = source && source !== 'mic' ? source : this.choice.input ?? {};
      const track = this.stream?.getAudioTracks()[0];
      const same = track && track.readyState === 'live' && (!wanted.deviceId || track.getSettings().deviceId === wanted.deviceId);
      let stream = this.stream;
      try {
        if (!same) stream = await this.openStream(wanted);
      } catch (why) {
        if (picked || !(why instanceof MissingInput)) throw why;
        this.input?.disconnect();
        this.input = null;
        this.wasMic = true;
        this.note = why.message;
        return this.latency();
      }
      if (!same) this.measured = null;
      const settings = stream.getAudioTracks()[0]?.getSettings?.() ?? {};
      this.input?.disconnect();
      this.input = null;
      this.wasMic = true;
      const node = this.ctx.createMediaStreamSource(stream);
      // Every channel the stream has (a browser that doesn't say: stereo),
      // up to what a node takes (32).
      this.channels = Math.min(settings.channelCount ?? 2, 32);
      const plan = channelPlan(wanted.channel ?? 0, this.channels);
      this.channel = plan.channel;
      this.note = plan.note;
      this.node.channelCount = Math.max(1, this.channels);
      await this.ask({ input: { channel: plan.channel } });
      const inputs = (await navigator.mediaDevices.enumerateDevices().catch(() => [])).filter((d) => d.kind === 'audioinput');
      const opened = inputs.find((d) => d.deviceId === settings.deviceId);
      // The system's default by its own id: another day it's another device.
      const device = (opened?.deviceId === 'default' && inputs.find((d) => d.deviceId !== 'default' && d.groupId && d.groupId === opened.groupId)) || opened;
      this.choice.input = { deviceId: device?.deviceId ?? settings.deviceId ?? wanted.deviceId, label: device?.label ?? wanted.label ?? '', channel: wanted.channel ?? 0 };
      saveChoice(this.choice);
      source = node;
    } else {
      this.input?.disconnect();
      this.wasMic = false;
    }
    this.input = source;
    source.connect(this.node);
    if (this.ctx.state !== 'running') await this.ctx.resume();
    return this.latency();
  }

  /** The output device (where the context can choose: Chrome, Edge; not Safari or Firefox). */
  async useOutput(deviceId) {
    if (!this.own || typeof this.ctx.setSinkId !== 'function') return false;
    await this.ctx.setSinkId(deviceId ?? '');
    this.measured = null;
    const device = (await SignalRig.devices()).outputs.find((d) => d.deviceId === deviceId);
    this.choice.output = deviceId ? { deviceId, label: device?.label ?? '' } : null;
    saveChoice(this.choice);
    return true;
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
    this.stream?.getTracks().forEach((track) => track.stop());
    this.stream = null;
    return this.command('unload');
  }

  /**
   * The rig ended for good: its input let go of, its module freed, its own
   * context closed. A page that loads rigs all evening keeps none of them.
   */
  async close() {
    if (this.heard.signal.aborted) return;
    this.heard.abort();
    this.stream?.getTracks().forEach((track) => track.stop());
    this.stream = null;
    this.input?.disconnect();
    this.input = null;
    this.wasMic = false;
    await Promise.race([this.ask({ close: true }).catch(() => {}), new Promise((done) => setTimeout(done, 1000))]);
    this.ended = true;
    for (const waiting of this.pending?.values() ?? []) waiting.reject(new Error('the rig was closed'));
    this.pending?.clear();
    this.node.disconnect();
    if (this.own) await this.ctx.close();
  }

  stats() {
    return this.ask({ stats: true });
  }

  /**
   * The round trip, measured: a burst played out on this context's output
   * and found on the chosen input channel (a loopback cable, or the
   * interface's own loopback), `clicks` times. The rig is silenced while it
   * runs. `amplitude`: the burst's peak (0.5, about -6 dBFS; lower for a
   * digital loopback no one should hear). Resolves to
   * `{ ms, minMs, maxMs, frames, clicks, rate, heard }` (`heard`: each
   * click's delay and how alike it was), with `ms` null when no click was
   * heard (no loopback).
   */
  async measure({ clicks = 5, threshold = 0.3, amplitude = 0.5 } = {}) {
    if (!this.input) throw new Error('no input: load the rig first');
    if (this.ctx.state !== 'running') await this.ctx.resume();
    const rate = this.ctx.sampleRate;
    const burst = makeBurst(Math.round(rate / 500), amplitude);
    const probe = new AudioWorkletNode(this.ctx, 'signal-probe', {
      numberOfInputs: 1,
      numberOfOutputs: 1,
      outputChannelCount: [2],
      channelCount: this.node.channelCount,
      channelCountMode: 'explicit',
      channelInterpretation: 'discrete',
      processorOptions: { burst, channel: this.channel ?? 0, clicks, gap: Math.round(rate * 0.4), record: Math.round(rate * 0.4) },
    });
    const delays = [];
    const heard = [];
    const finished = new Promise((resolve) => {
      probe.port.onmessage = (e) => {
        if (e.data.done) return resolve();
        const found = findDelay(e.data.recorded, burst);
        heard.push(found);
        delays.push(found.confidence >= threshold ? found.frames : -1);
      };
    });
    await this.ask({ quiet: true });
    try {
      this.input.connect(probe);
      probe.connect(this.ctx.destination);
      await Promise.race([finished, new Promise((_, no) => setTimeout(() => no(new Error('the measure timed out')), 2000 + clicks * 1000))]);
    } finally {
      probe.disconnect();
      try {
        this.input.disconnect(probe);
      } catch {}
      await this.ask({ quiet: false });
    }
    const result = summarize(delays, rate);
    this.measured = result && { ...result, rate, heard };
    return this.measured ?? { heard, rate, ms: null };
  }

  // What the player hears late by: the context's own (its quantum and
  // the output device's), the input's, which no browser reports (the
  // track's settings say what was asked for, at best), and the whole trip
  // when it was measured.
  latency() {
    const baseMs = (this.ctx.baseLatency ?? 0) * 1000;
    const outputMs = (this.ctx.outputLatency ?? 0) * 1000;
    const settings = this.stream?.getAudioTracks()[0]?.getSettings?.() ?? {};
    const inputMs = (settings.latency ?? 0) * 1000;
    return {
      baseMs,
      outputMs,
      inputMs,
      totalMs: baseMs + outputMs + inputMs,
      measuredMs: this.measured?.ms ?? null,
      rate: this.ctx.sampleRate,
      channels: this.channels ?? 1,
      channel: this.channel ?? 0,
      input: this.choice?.input ?? null,
      output: this.choice?.output ?? null,
      canChooseOutput: this.own && typeof this.ctx.setSinkId === 'function',
      note: this.note,
    };
  }
}
