// What pitch really comes out of Keyflow's page: the piano's keys struck one
// at a time through the page's own engine (its worklet, on an AudioContext at
// `rate`), the sound taken off the end of the graph by an AnalyserNode, and
// each key's partials looked for at its own pitch and up to three semitones
// beside it. Runs in the page (Chrome, and WebKit in a simulator).
//
//   await pitches({ rate: 44100, keys: [59, 60, 61] })
//   // { rate: 44100, heard: [{ key: 60, off: 0, loud: 0.05 }, …] }   off in semitones
//
// `keyflow-check.mjs` gives the page its text, so it uses nothing from outside.
export async function pitches({ rate, keys, dist = '/engine/' }) {
  const { KeyflowEngine } = await import(`${dist}keyflow-engine.js`);
  // The page's engine stays the page's: another one says it is it.
  const [own, said] = [globalThis.keyflowEngine, document.documentElement.getAttribute('data-keyflow-sound')];
  const Context = globalThis.AudioContext || globalThis.webkitAudioContext;
  const context = new Context(rate ? { sampleRate: rate } : {});
  const wait = (ms) => new Promise((done) => setTimeout(done, ms));
  try {
    context.resume();
    const engine = await KeyflowEngine.open({ context, dist: new URL(dist, location.href) });
    // A song with a piano: the page's.
    engine.follow(JSON.stringify({ ...own.told, song: own.song, edits: [], media: [] }));
    for (const end = performance.now() + 30000; engine.piano !== 'ready' && performance.now() < end; ) await wait(50);
    if (engine.piano !== 'ready') throw new Error(`the piano: ${engine.piano} ${engine.pianoWhy ?? ''}`);
    await wait(500);
    const analyser = new AnalyserNode(context, { fftSize: 16384 });
    engine.studio.node.connect(analyser);
    const sound = new Float32Array(analyser.fftSize);
    const hz = (key) => 440 * 2 ** ((key - 69) / 12);
    const strength = (at) => {
      let [re, im] = [0, 0];
      const step = (2 * Math.PI * at) / context.sampleRate;
      for (let n = 0; n < sound.length; n += 1) {
        const windowed = sound[n] * (0.5 - 0.5 * Math.cos((2 * Math.PI * n) / sound.length));
        re += windowed * Math.cos(step * n);
        im += windowed * Math.sin(step * n);
      }
      return Math.hypot(re, im) / sound.length;
    };
    const heard = [];
    for (const key of keys) {
      engine.strike(new Uint8Array([key]));
      await wait(60 + (1000 * sound.length) / context.sampleRate);
      analyser.getFloatTimeDomainData(sound);
      let [off, most] = [null, 0];
      for (let step = -30; step <= 30; step += 1) {
        const partials = [1, 2, 3, 4].reduce((sum, n) => sum + strength(hz(key + step / 10) * n), 0);
        if (partials > most) [off, most] = [step / 10, partials];
      }
      heard.push({ key, off, loud: Math.max(...sound.map(Math.abs)) });
      await wait(900);
    }
    return { rate: context.sampleRate, heard };
  } finally {
    context.close();
    globalThis.keyflowEngine = own;
    if (said !== null) document.documentElement.setAttribute('data-keyflow-sound', said);
  }
}
