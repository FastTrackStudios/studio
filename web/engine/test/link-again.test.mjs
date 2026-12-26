// A show link whose connection drops is made again until it's closed:
// `node --test web/engine/test/link-again.test.mjs`.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { ShowLink } from '../js/studio-engine.js';

const wait = (ms) => new Promise((done) => setTimeout(done, ms));

test('a show link that drops is made again, and stays closed once closed', async () => {
  const made = [];
  globalThis.WebSocket = class {
    static OPEN = 1;
    readyState = 1;
    constructor() {
      made.push(this);
    }
    send() {}
    close() {
      this.onclose?.();
    }
  };
  const told = [];
  const engine = { context: { currentTime: 0 }, command: (command) => told.push(command) };
  const link = new ShowLink(engine, 'ws://show', { again: 5 });
  made[0].onclose();
  await wait(30);
  assert.equal(made.length, 2, 'joined again');
  made[1].onmessage({ data: '{"type":"position","seconds":4,"at_micros":0,"playing":true}' });
  assert.equal(told.at(-1).follow.seconds, 4);
  link.close();
  await wait(30);
  assert.equal(made.length, 2, 'closed is closed');
  assert.deepEqual(told.at(-1), { follow: null });
});
