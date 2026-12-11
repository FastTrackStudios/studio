// What a real capture costs in wasm: a standard WaveNet `.nam` (not in the
// repo: the captures are private, AGENTS.md) alone, and in the starter
// profile's scene (gate, comp, the capture, EQ, limiter), per 128-frame
// quantum at 48 kHz (2667 µs).
//
//   node js/test/bench.mjs <signal_web.wasm> <capture.nam> [seconds]

import fs from 'fs';
import { SignalModule } from '../signal_module.js';

const [wasmPath, capture, seconds = '10'] = process.argv.slice(2);
const module = new WebAssembly.Module(fs.readFileSync(wasmPath));
const bytes = fs.readFileSync(capture);
const quanta = Math.ceil((Number(seconds) * 48000) / 128);
const block = (id, kind, params = {}, extra = {}) => ({ id, kind: { signal: kind }, params, ...extra });

function run(name, blocks) {
  const rig = SignalModule.create(module, 48000, 128);
  rig.asset('capture.nam', bytes);
  const chain = { name, inputs: 2, outputs: 2, lanes: [{ name: 'Main', input: [0, 1], output: 0, blocks }], macros: [], bypass: false };
  rig.command({ load: { rig: { patches: [['a/a', chain]], playing: 'a/a' } } });
  const input = new Float32Array(128);
  const [l, r] = [new Float32Array(128), new Float32Array(128)];
  const times = [];
  let phase = 0;
  for (let q = 0; q < quanta; q++) {
    for (let i = 0; i < 128; i++) input[i] = 0.3 * Math.sin((phase += (2 * Math.PI * 110) / 48000));
    const t0 = process.hrtime.bigint();
    rig.process(input, l, r);
    times.push(Number(process.hrtime.bigint() - t0) / 1000);
  }
  times.sort((a, b) => a - b);
  const mean = times.reduce((a, b) => a + b, 0) / times.length;
  const p99 = times[Math.floor(times.length * 0.99)];
  console.log(`${name.padEnd(22)} mean ${mean.toFixed(0).padStart(5)} µs (${((mean / 2667) * 100).toFixed(1)}%)   p99 ${p99.toFixed(0).padStart(5)} µs   max ${times.at(-1).toFixed(0)} µs`);
}

const nam = block('amp', 'nam', {}, { state: 'capture.nam' });
run('capture alone', [nam]);
run('starter scene', [block('gate', 'gate', { threshold: -60 }), block('comp', 'comp'), nam, block('eq', 'eq'), block('limit', 'limiter')]);
run('scene + reverb, delay', [block('gate', 'gate'), block('comp', 'comp'), nam, block('eq', 'eq'), block('delay', 'delay'), block('reverb', 'reverb'), block('limit', 'limiter')]);
