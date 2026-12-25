// The web engine in a browser, on the fixture session (dist/fixture/,
// written by `cargo run -p studio-web-engine --example fixture`).
// `run.mjs` calls each of `window.tests` and reads what it returns.
import { StudioEngine, HttpRangeMedia, DriveMedia } from '../dist/studio-engine.js';
import { SignalRig } from '/signal/signal_rig.js';

const fixture = new URL('../dist/fixture/', location.href);
const log = (line) => (document.getElementById('log').textContent += line + '\n');
const wait = (ms) => new Promise((done) => setTimeout(done, ms));

async function session() {
  const project = await (await fetch(new URL('project.json', fixture))).json();
  const reference = new Float32Array(await (await fetch(new URL('reference.f32', fixture))).arrayBuffer());
  return { project, reference };
}

async function open(context, media = new HttpRangeMedia(fixture)) {
  return StudioEngine.open({ context, media, dist: new URL('../dist/', location.href) });
}

function rms(samples) {
  return Math.sqrt(samples.reduce((sum, s) => sum + s * s, 0) / samples.length);
}

window.tests = {
  /** The worklet's samples, rendered offline, against the desktop engine's. */
  async offline() {
    return nulls(new HttpRangeMedia(fixture));
  },

  /** The same, its media through Drive's signed URLs (serve.mjs's fake of the API). */
  async drive() {
    return nulls(new DriveMedia({ api: '/studio/api', space: 'fixture' }));
  },

  /**
   * The page's sound into an armed, monitored track, as a Signal rig's
   * node goes in (`engine.mountSignal`): a 220 Hz tone into input 2 is
   * heard; the same tone into input 0, which no track takes, is not.
   */
  async input() {
    const project = await (await fetch(new URL('input.json', fixture))).json();
    const heard = async (channel) => {
      const context = new OfflineAudioContext({ numberOfChannels: 2, length: 24000, sampleRate: 48000 });
      const engine = await open(context);
      const refused = await engine.load(project);
      if (refused) throw new Error(JSON.stringify(refused));
      const tone = new OscillatorNode(context, { frequency: 220 });
      const rig = { node: tone }; // what mountSignal takes: a source node
      engine.mountSignal(rig, channel);
      tone.start();
      const rendered = await context.startRendering();
      engine.close();
      return rms(rendered.getChannelData(0).subarray(4800));
    };
    const [taken, other] = [await heard(2), await heard(0)];
    log(`input: rms ${taken} on the track's channel, ${other} on another`);
    return { ok: taken > 0.2 && other === 0, rms: taken, otherRms: other };
  },
};

Object.assign(window.tests, {
  /**
   * A MIDI track on a sampled instrument, its FLAC pack handed over by the
   * page: each of its two strokes takes another sample, heard to its end
   * (nothing goes on decoding in a page).
   */
  async sampler() {
    const project = await (await fetch(new URL('sampler.json', fixture))).json();
    const context = new OfflineAudioContext({ numberOfChannels: 2, length: 96000, sampleRate: 48000 });
    const told = [];
    let brought;
    const into = new Promise((done) => (brought = (name, why) => (told.push([name, why]), done())));
    const engine = await StudioEngine.open({
      context,
      media: new HttpRangeMedia(fixture),
      dist: new URL('../dist/', location.href),
      instrument: async (name) => new Uint8Array(await (await fetch(new URL(`${name}.signalpack`, fixture))).arrayBuffer()),
      brought,
    });
    const refused = await engine.load(project);
    if (refused) return { ok: false, why: refused };
    await into;
    await engine.play();
    const sound = (await context.startRendering()).getChannelData(0);
    engine.close();
    // How many times it goes up through zero in a second.
    const pitch = (from, to) => {
      let up = 0;
      for (let k = from * 48000 + 1; k < to * 48000; k++) if (sound[k - 1] < 0 && sound[k] >= 0) up += 1;
      return up / (to - from);
    };
    const strokes = [[0.6, 0.9, 440], [1.6, 1.9, 660]].map(([from, to, hz]) => ({ hz, heard: pitch(from, to), rms: rms(sound.subarray(from * 48000, to * 48000)) }));
    log(`sampler: ${JSON.stringify(strokes)}`);
    return { ok: told.length === 1 && told[0][1] === null && strokes.every(({ hz, heard, rms }) => rms > 0.01 && Math.abs(hz - heard) < 8), strokes, told };
  },
});

Object.assign(window.tests, {
  /**
   * A recording at another rate than the engine's, as the decoder gives it:
   * a 10 kHz tone is that tone still, across the seam of two chunks.
   */
  async rates() {
    const worst = {};
    for (const [from, to] of [[44100, 48000], [48000, 44100], [96000, 44100]]) {
      const url = URL.createObjectURL(new Blob([tone(10000, from)]));
      const worker = new Worker(new URL('../dist/decoder-worker.js', location.href), { type: 'module' });
      worker.postMessage({ type: 'init', access: { kind: 'urls', urls: { 'tone.wav': url } }, rate: to });
      const chunk = (n) => new Promise((done, fail) => {
        worker.onmessage = ({ data }) => (data.type === 'chunk' ? done(data.samples) : fail(new Error(data.why)));
        worker.postMessage({ type: 'chunk', id: 'tone.wav', chunk: n });
      });
      const heard = [...await chunk(0), ...await chunk(1)];
      worker.terminate();
      URL.revokeObjectURL(url);
      // Past its first frames, where the tone starts from nothing.
      worst[`${from} to ${to}`] = heard.reduce((most, s, k) => (k < 200 ? most : Math.max(most, Math.abs(s - 0.5 * Math.sin((2 * Math.PI * 10000 * k) / to)))), 0);
    }
    log(`rates: ${JSON.stringify(worst)}`);
    return { ok: Object.values(worst).every((off) => off < 1e-4), worst };
  },
});

/** Two seconds of a tone, half full scale: a mono WAV of 32-bit floats. */
function tone(hz, rate) {
  const frames = 2 * rate;
  const view = new DataView(new ArrayBuffer(44 + 4 * frames));
  const text = (at, word) => [...word].forEach((letter, k) => view.setUint8(at + k, letter.charCodeAt(0)));
  text(0, 'RIFF');
  view.setUint32(4, 36 + 4 * frames, true);
  text(8, 'WAVEfmt ');
  view.setUint32(16, 16, true);
  view.setUint16(20, 3, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, rate, true);
  view.setUint32(28, 4 * rate, true);
  view.setUint16(32, 4, true);
  view.setUint16(34, 32, true);
  text(36, 'data');
  view.setUint32(40, 4 * frames, true);
  for (let k = 0; k < frames; k++) view.setFloat32(44 + 4 * k, 0.5 * Math.sin((2 * Math.PI * hz * k) / rate), true);
  return view.buffer;
}

async function nulls(media) {
    const { project, reference } = await session();
    const frames = reference.length / 2;
    const context = new OfflineAudioContext({ numberOfChannels: 2, length: frames, sampleRate: 48000 });
    const engine = await open(context, media);
    const refused = await engine.load(project);
    if (refused) return { ok: false, why: refused };
    await engine.prefetch();
    await engine.play();
    const began = performance.now();
    const rendered = await context.startRendering();
    const took = performance.now() - began;
    const [left, right] = [rendered.getChannelData(0), rendered.getChannelData(1)];
    let worst = 0, at = 0;
    for (let k = 0; k < frames; k++) {
      const d = Math.max(Math.abs(left[k] - reference[2 * k]), Math.abs(right[k] - reference[2 * k + 1]));
      if (d > worst) [worst, at] = [d, k];
    }
    const loud = reference.reduce((most, s) => Math.max(most, Math.abs(s)), 0);
    log(`offline: worst difference ${worst} at frame ${at}; ${frames} frames in ${took.toFixed(0)} ms`);
    engine.close();
    return { ok: worst < 1e-5 && loud > 0.1, worst, at, loud, frames, renderMs: took, realtimeFactor: frames / 48 / took, failures: engine.failures };
}

Object.assign(window.tests, {
  /**
   * Signal's real rig ('signal-rig', apps/signal/web-assembly) mounted in the
   * engine's graph as docs/web.md says: a tone through an EQ with +4 dB of
   * output gain, into input 2, heard through the armed track. Against the
   * tone straight into input 2: 4 dB louder.
   */
  async signal() {
    const project = await (await fetch(new URL('input.json', fixture))).json();
    const rigJson = {
      patches: [['a/a', { inputs: 2, outputs: 2, name: 'a', lanes: [{
        name: 'Main', input: [0, 1], output: 0, gain_db: 0, mute: false,
        blocks: [{ id: 'x', bypass: false, kind: { signal: 'eq' }, params: { output_gain: 4.0 } }],
      }] }]],
      playing: 'a/a',
    };
    const heard = async (withRig) => {
      const context = new OfflineAudioContext({ numberOfChannels: 2, length: 24000, sampleRate: 48000 });
      const engine = await open(context);
      const refused = await engine.load(project);
      if (refused) throw new Error(JSON.stringify(refused));
      const tone = new OscillatorNode(context, { frequency: 220 });
      let loaded = null;
      if (withRig) {
        const rig = await SignalRig.create({ base: '/signal/', context, connect: false });
        tone.connect(rig.node); // useInput('mic') in a page; resume() isn't for an offline context
        loaded = await rig.load(rigJson, async () => null);
        engine.mountSignal(rig, 2);
      } else {
        tone.connect(engine.input(2));
      }
      tone.start();
      const rendered = await context.startRendering();
      engine.close();
      return { rms: rms(rendered.getChannelData(0).subarray(9600)), loaded };
    };
    const dry = await heard(false);
    const wet = await heard(true);
    const gainDb = 20 * Math.log10(wet.rms / dry.rms);
    log(`signal: dry ${dry.rms}, through the rig ${wet.rms} (${gainDb.toFixed(2)} dB)`);
    return { ok: Math.abs(gainDb - 4) < 0.5, gainDb, dryRms: dry.rms, wetRms: wet.rms, loaded: wet.loaded };
  },


  /** Synced: follows a leader over a WebSocket (serve.mjs's fake one, its clock 7 s off). */
  async follows() {
    const { project } = await session();
    const context = new AudioContext({ sampleRate: 48000, latencyHint: 'interactive' });
    await context.resume();
    const engine = await open(context);
    await engine.load(project);
    const link = engine.follow(`ws://${location.host}/show`);
    await wait(3000);
    const report = engine.report;
    const following = report.following;
    await link.close();
    await wait(50);
    const after = engine.report;
    engine.close();
    await context.close();
    log(`follows: ${JSON.stringify(following)}`);
    const behindMs = following && following.behind !== null ? following.behind * 1000 : null;
    return {
      ok: report.transport.playing && behindMs !== null && Math.abs(behindMs) < 10 && after.following === null,
      behindMs,
      roundTripMs: following?.round_trip_ms,
      rate: following?.rate,
      seconds: report.seconds,
      underruns: report.underruns,
    };
  },

  /** Live: plays, streams in time, seeks, loops and stops. */
  async realtime() {
    const { project, reference } = await session();
    const context = new AudioContext({ sampleRate: 48000, latencyHint: 'interactive' });
    await context.resume();
    const engine = await open(context);
    const refused = await engine.load(project);
    if (refused) return { ok: false, why: refused };
    const checks = {};
    await engine.play();
    await wait(1500);
    const playing = engine.report;
    checks.plays = playing.transport.playing && playing.seconds > 1.0 && playing.seconds < 2.0;
    const tapped = await engine.tap(12000);
    checks.sounds = rms(tapped.left) > 0.01;
    checks.inTime = engine.report.underruns === 0;
    await engine.seek(3.0);
    await wait(200);
    checks.seeks = engine.report.seconds >= 3.0 && engine.report.seconds < 3.5;
    await engine.loop(1.0, 1.5);
    await engine.seek(1.0);
    await wait(1200);
    checks.loops = engine.report.seconds >= 1.0 && engine.report.seconds < 1.5;
    await engine.stop();
    await wait(100);
    checks.stops = !engine.report.transport.playing;
    // The mixer: every strip muted is silence (after the fader's ramp).
    await engine.loop(0, 4, false);
    await engine.play();
    await engine.act({ action: 'mute_all', muted: true });
    await wait(100);
    const muted = await engine.tap(4800);
    checks.mutes = rms(muted.left) < 1e-5;
    const report = engine.report;
    const shared = engine.playhead();
    log(`realtime: ${JSON.stringify(checks)}; base latency ${context.baseLatency}, output latency ${context.outputLatency}`);
    engine.close();
    await context.close();
    return {
      ok: Object.values(checks).every(Boolean),
      checks,
      underruns: report.underruns,
      isolated: crossOriginIsolated,
      sharedPlayhead: shared,
      baseLatency: context.baseLatency,
      outputLatency: context.outputLatency,
      referenceRms: rms(reference),
    };
  },
});
log('ready');
