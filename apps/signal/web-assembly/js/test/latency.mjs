// The page side's pure parts (signal_rig.js): the remembered choice, the
// channel plan, the round-trip measure's burst finding. No browser needed.
//
//   node apps/signal/web-assembly/js/test/latency.mjs

import assert from 'node:assert/strict';
import { channelPlan, chosenDevice, findDelay, inputConstraints, makeBurst, savedChoice, summarize } from '../signal_rig.js';

const tests = [];
const test = (name, run) => tests.push([name, run]);

test('a burst is found where it was put, in either polarity, under noise', () => {
  const burst = makeBurst(96);
  for (const [at, sign] of [[0, 1], [517, 1], [9000, -1]]) {
    const recorded = new Float32Array(19200);
    let seed = 7;
    for (let i = 0; i < recorded.length; i++) {
      seed = (seed * 1103515245 + 12345) >>> 0;
      recorded[i] = ((seed / 2 ** 32) * 2 - 1) * 0.01;
    }
    for (let k = 0; k < burst.length; k++) recorded[at + k] += sign * 0.3 * burst[k];
    const found = findDelay(recorded, burst);
    assert.equal(found.frames, at);
    assert.ok(found.confidence > 0.8, `confidence ${found.confidence}`);
  }
});

test('silence and noise alone are not a click', () => {
  const burst = makeBurst(96);
  assert.equal(findDelay(new Float32Array(4800), burst).confidence, 0);
  const noise = new Float32Array(4800).map((_, i) => Math.sin(i * 12.9898) * 0.2);
  assert.ok(findDelay(noise, burst).confidence < 0.3);
});

test('the median click, and unheard ones left out', () => {
  const got = summarize([480, -1, 482, 481], 48000);
  assert.equal(got.frames, 481);
  assert.equal(got.clicks, 3);
  assert.ok(Math.abs(got.ms - 481 / 48) < 1e-9 && Math.abs(got.minMs - 10) < 1e-9 && Math.abs(got.maxMs - 482 / 48) < 1e-9);
  assert.equal(summarize([-1, -1], 48000), null);
});

test('a channel the stream has is played; one it lacks falls back to the first, said', () => {
  assert.deepEqual(channelPlan(24, 64), { channel: 24, note: null });
  const fallback = channelPlan(24, 2);
  assert.equal(fallback.channel, 0);
  assert.match(fallback.note, /gave 2 channels/);
  assert.match(fallback.note, /not 25/);
});

test('the instrument is asked for raw: no voice processing, every channel, the device exactly', () => {
  const { audio } = inputConstraints('abc', 64);
  assert.equal(audio.echoCancellation, false);
  assert.equal(audio.noiseSuppression, false);
  assert.equal(audio.autoGainControl, false);
  assert.deepEqual(audio.deviceId, { exact: 'abc' });
  assert.deepEqual(audio.channelCount, { ideal: 64 });
  assert.equal(inputConstraints(undefined).audio.deviceId, undefined);
});

test('a device is found by id, else by label (ids change between sessions)', () => {
  const devices = [{ deviceId: 'a', label: 'Galaxy 32' }, { deviceId: 'b', label: 'Guitar DI' }];
  assert.equal(chosenDevice(devices, { deviceId: 'b' }).label, 'Guitar DI');
  assert.equal(chosenDevice(devices, { deviceId: 'old', label: 'Galaxy 32' }).deviceId, 'a');
  assert.equal(chosenDevice(devices, { deviceId: 'old', label: 'gone' }), null);
});

test('the remembered choice reads back, and bad storage is no choice', () => {
  const store = new Map([['signal.audio', JSON.stringify({ input: { deviceId: 'a', channel: 3 } })]]);
  const storage = { getItem: (k) => store.get(k) ?? null };
  assert.deepEqual(savedChoice(storage), { input: { deviceId: 'a', channel: 3 }, output: null });
  assert.deepEqual(savedChoice({ getItem: () => '{' }), { input: null, output: null });
  assert.deepEqual(savedChoice(undefined), { input: null, output: null });
});

let failed = 0;
for (const [name, run] of tests) {
  try {
    run();
    console.log(`ok   ${name}`);
  } catch (why) {
    failed++;
    console.log(`FAIL ${name}\n     ${why.message}`);
  }
}
console.log(`${tests.length - failed} passed, ${failed} failed`);
process.exit(failed ? 1 : 0);
