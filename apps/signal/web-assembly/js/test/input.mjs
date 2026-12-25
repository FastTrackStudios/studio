// The page side's instrument input (signal_rig.js), on a made-up browser: the
// interface missing at Load, unplugged and back, an input that won't open.
//
//   node apps/signal/web-assembly/js/test/input.mjs

import assert from 'node:assert/strict';
import { MissingInput, SignalRig } from '../signal_rig.js';

const INTERFACE = { kind: 'audioinput', deviceId: 'usb', label: 'MiniFuse 4' };
const LAPTOP = { kind: 'audioinput', deviceId: 'mic', label: 'Built-in Microphone' };

class Node extends EventTarget {
  to = null;
  connect(to) {
    this.to = to;
  }
  disconnect() {
    this.to = null;
  }
}

/** A browser with `plugged` devices, and a rig on it that remembers the interface. */
function browser(plugged) {
  const media = new EventTarget();
  media.plugged = plugged;
  media.refuses = null;
  media.enumerateDevices = async () => media.plugged;
  media.getUserMedia = async ({ audio }) => {
    const id = audio.deviceId?.exact;
    const device = id ? media.plugged.find((d) => d.deviceId === id) : media.plugged[0];
    if (!device) throw Object.assign(new Error('no such device'), { name: 'OverconstrainedError' });
    if (media.refuses === device.deviceId) throw Object.assign(new Error('in use'), { name: 'NotReadableError' });
    const track = { readyState: 'live', getSettings: () => ({ deviceId: device.deviceId, channelCount: 2 }), stop: () => (track.readyState = 'ended') };
    return { device, track, getTracks: () => [track], getAudioTracks: () => [track] };
  };
  Object.defineProperty(globalThis, 'navigator', { value: { mediaDevices: media }, configurable: true });
  globalThis.localStorage = { kept: null, getItem: () => localStorage.kept, setItem: (_, text) => (localStorage.kept = text) };
  const ctx = new EventTarget();
  Object.assign(ctx, {
    state: 'running',
    resume: async () => (ctx.state = 'running'),
    close: async () => (ctx.state = 'closed'),
    createMediaStreamSource: (stream) => Object.assign(new Node(), { stream }),
  });
  const rig = new SignalRig();
  Object.assign(rig, { ctx, own: true, node: new Node(), measured: { ms: 7 }, note: null });
  rig.choice = { input: { deviceId: 'usb', label: 'MiniFuse 4', channel: 0 }, output: null };
  rig.ask = async () => null;
  rig.listen();
  return { media, rig, ctx, plug: (now) => ((media.plugged = now), media.dispatchEvent(new Event('devicechange'))) };
}
const settled = () => new Promise((done) => setTimeout(done, 5));

const tests = {
  async 'the interface off at Load: nothing plays in its place, and it is heard once it is on'() {
    const { rig, plug } = browser([LAPTOP]);
    const said = await rig.useInput();
    assert.equal(rig.input, null);
    assert.match(said.note, /MiniFuse 4 isn't plugged in/);
    assert.equal(rig.choice.input.deviceId, 'usb', 'the choice is kept');
    plug([LAPTOP, INTERFACE]);
    await settled();
    assert.equal(rig.input.stream.device.deviceId, 'usb');
    assert.equal(rig.input.to, rig.node);
    assert.equal(rig.latency().note, null);
  },
  async 'its cable out and in again'() {
    const { rig, plug } = browser([LAPTOP, INTERFACE]);
    await rig.useInput();
    rig.stream.track.readyState = 'ended';
    plug([LAPTOP]);
    await settled();
    assert.equal(rig.input, null);
    plug([LAPTOP, INTERFACE]);
    await settled();
    assert.equal(rig.input.stream.device.deviceId, 'usb');
  },
  async 'an input that will not open leaves the one playing'() {
    const { rig, media } = browser([LAPTOP, INTERFACE]);
    await rig.useInput();
    const playing = rig.input;
    media.refuses = 'mic';
    await assert.rejects(rig.useInput({ deviceId: 'mic', channel: 0 }), /in use/);
    await assert.rejects(rig.useInput({ deviceId: 'gone', channel: 0 }), MissingInput);
    assert.equal(rig.input, playing);
    assert.equal(playing.to, rig.node);
  },
  async 'the default input is remembered as the device it was'() {
    const groups = [{ ...LAPTOP, groupId: 'a' }, { ...INTERFACE, groupId: 'b' }];
    const DEFAULT = { kind: 'audioinput', deviceId: 'default', label: 'Default - MiniFuse 4', groupId: 'b' };
    const { rig, plug } = browser([DEFAULT, ...groups]);
    rig.choice.input = null;
    await rig.useInput();
    assert.equal(rig.choice.input.deviceId, 'usb');
    // One remembered as the default, before.
    rig.choice.input = { deviceId: 'default', label: 'Default - MiniFuse 4', channel: 0 };
    rig.stream.track.readyState = 'ended';
    plug([{ ...DEFAULT, label: 'Default - Built-in Microphone', groupId: 'a' }, groups[0]]);
    await settled();
    assert.equal(rig.input, null, 'the laptop is not the interface');
  },
  async 'two channels picked in a hurry: one input, the last'() {
    const { rig } = browser([LAPTOP, INTERFACE]);
    await rig.useInput();
    const made = [];
    const make = rig.ctx.createMediaStreamSource;
    rig.ctx.createMediaStreamSource = (stream) => (made.push(make(stream)), made.at(-1));
    await Promise.all([rig.useInput({ deviceId: 'usb', channel: 0 }), rig.useInput({ deviceId: 'usb', channel: 1 })]);
    assert.equal(made.filter((node) => node.to).length, 1);
    assert.equal(rig.choice.input.channel, 1);
  },
  async 'an input listed a moment after the first change'() {
    const { rig, plug } = browser([LAPTOP]);
    await rig.useInput();
    plug([LAPTOP]);
    plug([LAPTOP, INTERFACE]);
    await settled();
    assert.equal(rig.input.stream.device.deviceId, 'usb');
  },
  async 'another input: what was measured is not its'() {
    const { rig } = browser([LAPTOP, INTERFACE]);
    await rig.useInput();
    rig.measured = { ms: 7 };
    assert.equal((await rig.useInput({ deviceId: 'usb', channel: 1 })).measuredMs, 7);
    assert.equal((await rig.useInput({ deviceId: 'mic', channel: 0 })).measuredMs, null);
  },
  async 'stopped under it, the context goes on; closed, it is left alone'() {
    const { rig, ctx, plug } = browser([LAPTOP, INTERFACE]);
    await rig.useInput();
    ctx.state = 'interrupted';
    ctx.dispatchEvent(new Event('statechange'));
    assert.equal(ctx.state, 'running');
    const { track } = rig.stream;
    await rig.close();
    assert.equal(track.readyState, 'ended');
    assert.equal(ctx.state, 'closed');
    plug([INTERFACE]);
    await settled();
    assert.equal(rig.input, null);
  },
};

for (const [name, run] of Object.entries(tests)) {
  await run();
  console.log(`ok  ${name}`);
}
