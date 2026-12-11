// The wasm module against the native engine: each case `tests/null.rs`
// wrote (SIGNAL_WEB_FIXTURES), run through signal_web.wasm as the worklet
// runs it (128 frames a call, the changes at their frames), its output
// compared with the native engine's. Also its cost: microseconds per
// 128-frame quantum, against the 2667 µs a quantum lasts at 48 kHz.
//
//   node js/test/null.mjs <signal_web.wasm> <fixtures dir> [--tolerance-db -90]
//
// Native and wasm run the same Rust; they differ only where the platform's
// float maths does (libm's sin/exp/pow on wasm, glibc's natively), so the
// bar is a difference below -90 dBFS, not zero.

import fs from 'fs';
import path from 'path';
import { SignalModule } from '../signal_module.js';

const [wasmPath, dir, ...rest] = process.argv.slice(2);
const toleranceDb = rest[0] === '--tolerance-db' ? Number(rest[1]) : -90;
const bytes = fs.readFileSync(wasmPath);
const module = new WebAssembly.Module(bytes);
const floats = (file) => {
  const b = fs.readFileSync(file);
  return new Float32Array(b.buffer, b.byteOffset, b.byteLength / 4);
};
const db = (x) => (x > 0 ? 20 * Math.log10(x) : -Infinity);

let failed = 0;
const rows = [];
for (const name of fs.readdirSync(dir).sort()) {
  const here = path.join(dir, name);
  const c = JSON.parse(fs.readFileSync(path.join(here, 'case.json'), 'utf8'));
  const rig = SignalModule.create(module, c.rate, 128);
  for (const [p, file] of Object.entries(c.files)) rig.asset(p, fs.readFileSync(path.join(here, file)));
  rig.command({ load: { rig: c.rig } });
  const input = floats(path.join(here, 'input.f32'));
  const want = [floats(path.join(here, 'left.f32')), floats(path.join(here, 'right.f32'))];
  const got = [new Float32Array(input.length), new Float32Array(input.length)];
  let next = 0;
  const t0 = process.hrtime.bigint();
  for (let at = 0; at < input.length; at += 128) {
    while (next < c.changes.length && c.changes[next].frame <= at) rig.command(c.changes[next++].command);
    const end = Math.min(at + 128, input.length);
    rig.process(input.subarray(at, end), got[0].subarray(at, end), got[1].subarray(at, end));
  }
  const us = Number(process.hrtime.bigint() - t0) / 1000 / Math.ceil(input.length / 128);
  let diff = 0;
  let peak = 0;
  for (let ch = 0; ch < 2; ch++)
    for (let i = 0; i < input.length; i++) {
      diff = Math.max(diff, Math.abs(want[ch][i] - got[ch][i]));
      peak = Math.max(peak, Math.abs(want[ch][i]));
    }
  const ok = db(diff) < toleranceDb && peak > 1e-4;
  if (!ok) failed++;
  rows.push({ name, ok, diffDb: db(diff), us });
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${name.padEnd(18)} difference ${db(diff).toFixed(1).padStart(7)} dBFS   ${us.toFixed(1).padStart(7)} µs/quantum (${((us / 2667) * 100).toFixed(1)}% of 48 kHz)`);
}
console.log(failed ? `${failed} case(s) failed` : `all ${rows.length} cases null below ${toleranceDb} dBFS`);
process.exit(failed ? 1 : 0);
