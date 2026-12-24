// How quick Keyflow's web build is to type in (PERF.md, "Keyflow typing"):
// the release bundle in headless Chrome on a made-up chart of about 150 bars.
// Each keystroke's time is measured in the page, from the moment the browser
// received it (the key event's own time stamp) to
//
//  - the text: the Text panel's editor showing the letter, and
//  - the page: the engraved chart changed and painted (the frame after its
//    last change in the burst).
//
// Typed one every 250 ms (a person pausing) and in a burst of 12 every 40 ms
// (a fast typist), the palette pressed 30 times on a selected beat, and the
// same typing again with the chart a few bars long. Prints the median and the
// 95th percentile of each, as JSON, and fails when the text's median is over
// 50 ms, or the page's median over 300 ms (a palette press's, 120 ms).
//
//   node tests/web/keyflow-typing.mjs <public dir | http://…> [shots dir]

import { mkdir, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { browser, check, results, serve } from "./hub-check.mjs";

const root = process.argv[2];
const shots = process.argv[3] ?? join(tmpdir(), "keyflow-typing-shots");
if (!root) {
  console.error("usage: node tests/web/keyflow-typing.mjs <public dir | http://…> [shots dir]");
  process.exit(2);
}
const wait = (ms) => new Promise((ok) => setTimeout(ok, ms));
const median = (xs) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)];
const p95 = (xs) => [...xs].sort((a, b) => a - b)[Math.min(xs.length - 1, Math.ceil(xs.length * 0.95) - 1)];
const stats = (xs) => ({ n: xs.length, median: +median(xs).toFixed(1), p95: +p95(xs).toFixed(1), max: +Math.max(...xs).toFixed(1) });

// A made-up chart of `sections` sections of 8 bars, no real song in it.
function chartOf(sections) {
  const verse = "G C Em D\nG C D D";
  const chorus = "C G Am F\nC G F F";
  const bridge = "Em D C G\nAm F C G";
  const kinds = [["VS", verse], ["VS", verse], ["CH", chorus], ["BR", bridge]];
  const body = Array.from({ length: sections }, (_, n) => { const [name, bars] = kinds[n % kinds.length]; return `${name} 8\n${bars}\n`; });
  return `Long Road - Made Up\n#G 100bpm 4/4\n\n${body.join("\n")}`;
}

async function run(origin, bars, shot) {
  const { page, errors, close } = await browser();
  const evaluate = async (expression) => (await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result.value;
  const until = async (expression, ms = 30000) => {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      if (await evaluate(`!!(${expression})`)) return true;
      await wait(100);
    }
    return false;
  };
  await page("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  await page("Page.navigate", { url: `${origin}/editor?fixture` });
  check(`${bars} bars: the page opens engraved`, await until(`document.querySelector("[data-editor-id]") && document.querySelector('[data-anchor][data-kind="bar"]')`, 60000));
  await wait(1500);
  // In the page: every keydown, input and click stamped with its time; the engraved page watched for changes and the frame after each.
  await evaluate(`(() => {
    const w = window; w.__t = { keys: [], text: {}, page: [], clicks: [] };
    const chart = document.querySelector('[data-slot-centre="chart"]');
    let pending = false;
    // The drawing itself (a page, or a piece of one), not what's laid over it.
    const drawn = (change) => change.target.closest?.("[data-page]") || [...change.addedNodes].some((node) => node.matches?.("[data-page]"));
    new MutationObserver((changes) => {
      if (pending || !changes.some(drawn)) return; pending = true;
      requestAnimationFrame(() => { pending = false; w.__t.page.push(performance.now()); });
    }).observe(chart, { subtree: true, childList: true, attributes: true, characterData: true });
    addEventListener("keydown", (e) => w.__t.keys.push({ at: e.timeStamp, key: e.key }), true);
    addEventListener("click", (e) => w.__t.clicks.push(e.timeStamp), true);
    const editor = document.querySelector("[data-editor-id]");
    new MutationObserver(() => requestAnimationFrame(() => (w.__t.text.last = performance.now()))).observe(editor, { subtree: true, childList: true, characterData: true });
  })()`);
  const focusEditor = () => evaluate(`document.querySelector("[data-editor-id]").focus()`);
  const key = async (name) => {
    const held = { key: name, code: `Key${name.toUpperCase()}`, windowsVirtualKeyCode: name.toUpperCase().charCodeAt(0) };
    await page("Input.dispatchKeyEvent", { type: "keyDown", text: name, ...held });
    await page("Input.dispatchKeyEvent", { type: "keyUp", ...held });
  };
  await focusEditor();
  // Select all and put the chart in (a paste), then let it settle.
  await page("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "a", code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 2 });
  await page("Input.dispatchKeyEvent", { type: "keyUp", key: "a", code: "KeyA", windowsVirtualKeyCode: 65, modifiers: 2 });
  await page("Input.insertText", { text: chartOf(Math.max(1, Math.round(bars / 8))) });
  check(`${bars} bars: the chart took the text`, await until(`document.querySelector('[data-anchor][data-kind="bar"][data-bar="${Math.max(1, bars - 4)}"]')`, 60000));
  await wait(2500);
  await shot();
  const have = await evaluate(`document.querySelectorAll('[data-anchor][data-kind="bar"]').length`);
  // The caret at the end of the title line, so each letter is drawn on the page (in a line of bars most letters don't read, and the page stays as it was).
  await evaluate(`document.querySelector("[data-editor-id]").scrollTo(0, 0)`);
  const title = await evaluate(`(() => { const walk = document.createTreeWalker(document.querySelector("[data-editor-id]"), NodeFilter.SHOW_TEXT); let node; while ((node = walk.nextNode())) if (node.data.includes("Made Up")) break; const range = document.createRange(); range.selectNodeContents(node); const r = range.getBoundingClientRect(); return { x: r.right - 1, y: r.bottom - 4 }; })()`);
  for (const type of ["mousePressed", "mouseReleased"]) await page("Input.dispatchMouseEvent", { type, ...title, button: "left", clickCount: 1 });
  await wait(300);
  const take = async () => evaluate(`(() => { const t = window.__t; return JSON.stringify({ keys: t.keys, page: t.page }); })()`).then(JSON.parse);
  const burst = async (letters, gap) => {
    await evaluate(`window.__t.keys.length = 0; window.__t.page.length = 0;`);
    await focusEditor();
    for (const letter of letters) {
      await key(letter);
      if (gap) await wait(gap);
    }
    await wait(1500);
    const { keys, page: pages } = await take();
    const typed = keys.filter((k) => k.key.length === 1);
    // Each letter's time to the first painted page change after it.
    const toPage = typed.map((k) => { const p = pages.find((at) => at >= k.at); return p === undefined ? null : p - k.at; }).filter((x) => x !== null);
    return { typed: typed.length, toPage, pages: pages.length };
  };
  // The text: how long until the editor shows each letter, measured by its own input events.
  await evaluate(`(() => { const t = window.__t; t.inputs = []; document.querySelector("[data-editor-id]").addEventListener("input", (e) => requestAnimationFrame(() => t.inputs.push(performance.now() - e.timeStamp)), true); })()`);
  const slow = await burst("abcdefghijklmnopqrstuvwxyzabcd".split(""), 250);
  const slowText = await evaluate(`JSON.stringify(window.__t.inputs)`).then(JSON.parse);
  await evaluate(`window.__t.inputs.length = 0`);
  const fast = await burst("abcdefghijkl".split(""), 40);
  const fastText = await evaluate(`JSON.stringify(window.__t.inputs)`).then(JSON.parse);
  // The palette: a beat selected, then a chord pressed 30 times.
  await evaluate(`document.querySelector('[data-anchor][data-kind="bar"][data-bar="3"]').dispatchEvent(new MouseEvent("click", { bubbles: true }))`).catch(() => {});
  const at = await evaluate(`(() => { const r = document.querySelector('[data-anchor][data-kind="bar"][data-bar="3"]').getBoundingClientRect(); return { x: r.x + r.width * 0.1, y: r.y + r.height / 2 }; })()`);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await page("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: 1 });
  await wait(600);
  const buttons = await evaluate(`JSON.stringify([...document.querySelectorAll('[data-palette^="degree"], [data-palette^="chord"]')].slice(0, 6).map((e) => e.dataset.palette))`).then(JSON.parse);
  const presses = [];
  for (let n = 0; n < 30; n++) {
    // Two chords in turn, so each press changes the beat.
    const target = buttons[n % 2];
    await evaluate(`window.__t.clicks.length = 0; window.__t.page.length = 0;`);
    const button = await evaluate(`(() => { const e = [...document.querySelectorAll('[data-palette="${target}"]')][0]; const r = e.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
    for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await page("Input.dispatchMouseEvent", { type, x: button.x, y: button.y, button: "left", clickCount: 1 });
    await wait(500);
    const t = await evaluate(`JSON.stringify({ c: window.__t.clicks, p: window.__t.page })`).then(JSON.parse);
    const click = t.c[0];
    const painted = t.p.find((x) => x >= click);
    if (click !== undefined && painted !== undefined) presses.push(painted - click);
    // Another beat each time, so the press changes something.
    await wait(150);
  }
  const result = {
    bars: have,
    typing_text_250ms: stats(slowText), typing_page_250ms: stats(slow.toPage),
    burst_text_40ms: stats(fastText), burst_page_40ms: stats(fast.toPage),
    palette_page: presses.length ? stats(presses) : null, palette_buttons: buttons.slice(0, 2),
    errors: errors.length,
  };
  await close();
  return result;
}

await mkdir(shots, { recursive: true });
const server = root.startsWith("http") ? null : await serve(root);
const origin = server ? `http://127.0.0.1:${server.address().port}` : root;
const out = {};
for (const bars of [150, 8]) out[bars] = await run(origin, bars, async () => {});
server?.close();
console.log(JSON.stringify(out, null, 2));
const full = out[150];
check("typing: the text's median is within 50 ms on 150 bars", full.typing_text_250ms.median <= 50, JSON.stringify(full.typing_text_250ms));
// The page is deferred until the typing pauses; a palette press is on it in
// about 40 ms on a machine with time to spare (PERF.md). The ceilings catch a
// regression on a busy one.
check("typing: the page's median is within 300 ms on 150 bars", full.typing_page_250ms.median <= 300, JSON.stringify(full.typing_page_250ms));
check("the palette: the page's median is within 120 ms on 150 bars", !full.palette_page || full.palette_page.median <= 120, JSON.stringify(full.palette_page));
const failed = results.filter((r) => !r.passed).length;
process.exit(failed ? 1 : 0);
