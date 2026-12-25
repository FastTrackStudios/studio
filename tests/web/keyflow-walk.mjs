// A random walk over Keyflow's web build in headless Chrome: anything on the
// chart or beside it pressed (by mouse, by finger), chords, notes and words
// typed letter by letter, keys, undo, the window made other sizes. A fault is
// an error in the page (a panic, a signal read while it's written), a page
// that answers nothing for 2 s, or a keyboard that goes nowhere. The native
// walk (`apps/keyflow/web-assembly/src/walk.rs`) goes further, faster; this
// one has the browser's own focus, input events and memory.
//
// The seed is printed and the same seed walks the same way; the fewest steps
// that still fail are looked for and printed, one a line, and walked again by
// giving them in a file.
//
//   node tests/web/keyflow-walk.mjs <public dir | http://…> [seconds] [seed] [steps file]

import { readFile } from "node:fs/promises";
import { browser, serve } from "./hub-check.mjs";

const [root, seconds = "60", first = "1", file] = process.argv.slice(2);
if (!root) {
  console.error("usage: node tests/web/keyflow-walk.mjs <public dir | http://…> [seconds] [seed] [steps file]");
  process.exit(2);
}
const SLOW = 2000;
const STEPS = 80;
const wait = (ms) => new Promise((ok) => setTimeout(ok, ms));

// The same numbers for the same seed (mulberry32).
function dice(seed) {
  let at = seed >>> 0;
  const roll = () => {
    at = (at + 0x6d2b79f5) >>> 0;
    let t = Math.imul(at ^ (at >>> 15), 1 | at);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return (t ^ (t >>> 14)) >>> 0;
  };
  const below = (most) => roll() % most;
  return { below, one: (of) => of[below(of.length)] };
}

const KINDS = ["beat", "chord", "note", "rest", "section", "bar"];
const WORDS = ["Dm", "Am7/G", "F#m7b5/C", "N.C.", "G:maj7", "cdefgab", "4c 8d", "hel-lo", "love_", "Verse", "mf", "/", "|", "{", "6-", "b7", "\u00e9a", "."];
const KEYS = ["Enter", "Escape", "Tab", "Backspace", "Delete", "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageDown", " ", "n", "i", "+", "-", "?"];
const CHORDS = [["z", 2], ["z", 10], ["k", 2], ["l", 2], ["c", 2], ["v", 2], ["x", 2], ["a", 2], ["ArrowRight", 8], ["ArrowUp", 1]];
const SIZES = [[390, 844, 1], [844, 390, 1], [820, 1180, 1], [1440, 900, 0], [1024, 700, 0]];

// Every other seed begins at New chart and ends undone to nothing and done
// again; every fourth goes to the setlists first.
function stepsOf(seed) {
  const { below, one } = dice(seed);
  // Opened at this size: a phone begins on Home, a desktop on a chart.
  const steps = [["size", ...one(SIZES)]];
  if (seed % 2) {
    steps.push(["key", "n", 9], ["empty"]);
    for (let bar = 0; bar < 12; bar += 1) {
      steps.push(["press", one(["beat", "bar", "beat", "section"]), below(60), 1]);
      if (below(3)) steps.push(["key", "k", 2], ["type", one(WORDS)], ["key", "Enter", 0]);
      else if (below(2)) steps.push(["key", "n", 0], ["type", one(["c", "4d", "cdef", "8gab"])], ["key", "Escape", 0]);
      else steps.push(["key", ...one([["Delete", 0], ["ArrowRight", 0], ["ArrowUp", 0], ["ArrowDown", 0], ["z", 2], ["z", 10]])]);
    }
    return [...steps, ["back", 200]];
  }
  if (seed % 4 === 0) {
    steps.push(["key", "o", 3]);
    for (let row = 0; row < 12; row += 1) steps.push(["press", "beside", below(200), 1]);
  }
  while (steps.length < STEPS) {
    const what = below(100);
    if (what < 20) {
      // One thing selected, and the palette's or the keypad's pressed on it.
      steps.push(["press", one(KINDS), below(60), 1]);
      for (let more = 1 + below(4); more > 0; more -= 1) steps.push(["press", "beside", below(200), 1]);
    } else if (what < 45) {
      steps.push(["press", one(KINDS), below(60), below(5) === 0 ? 2 : 1]);
      if (below(4) === 0) steps.push(["key", "k", 2]);
      steps.push(["type", one(WORDS)]);
      if (below(3)) steps.push(["key", one(KEYS), 0]);
    } else if (what < 60) steps.push(["press", "any", below(400), 1]);
    else if (what < 78) steps.push(["key", one(KEYS), one([0, 0, 0, 8, 2])]);
    else if (what < 90) steps.push(["key", ...one(CHORDS)]);
    else if (what < 95) steps.push(["size", ...one(SIZES)]);
    else steps.push(["wait", 100 + below(900)]);
  }
  return steps;
}

const server = root.startsWith("http") ? null : await serve(root);
const origin = server ? `http://127.0.0.1:${server.address().port}` : root;

class Hung extends Error {}
const within = (promise, ms) => {
  let timer;
  return Promise.race([promise, new Promise((_, no) => { timer = setTimeout(() => no(new Hung("no answer")), ms); })]).finally(() => clearTimeout(timer));
};

// What can be pressed, its middle in the window and nothing of another over it.
const BESIDE = 'button,label[data-action],[role="button"],[data-touch-key],[data-tool],[data-menu-row],[data-phone]';
// `=name`: the one so called, for a file of steps.
const SPOT = (kind, at) => `(() => {
  const all = ${JSON.stringify(kind)}.startsWith("=") ? [...document.querySelectorAll(${JSON.stringify(`${BESIDE},[role="tab"]`)})].filter((one) => [...one.attributes].some((a) => a.value === ${JSON.stringify(kind.slice(1))})) : [...document.querySelectorAll(${JSON.stringify(kind === "beside" ? BESIDE : kind === "any" ? `${BESIDE},[role="tab"],input,[data-anchor]` : `[data-anchor][data-kind="${kind}"]`)})];
  const seen = all.map((one) => [one, one.getBoundingClientRect()]).filter(([, r]) => r.width >= 1 && r.height >= 1)
    .map(([one, r]) => [one, r.x + r.width / 2, r.y + r.height / 2]).filter(([, x, y]) => x > 0 && y > 0 && x < innerWidth && y < innerHeight);
  if (!seen.length) return null;
  const [one, x, y] = seen[${at} % seen.length];
  return { x, y, what: one.getAttribute("data-anchor") || one.getAttribute("aria-label") || one.title || one.textContent.slice(0, 40) };
})()`;
// The chart as drawn: everything on it, and what is written in how long it is
// for its height, the same at any zoom.
const DRAWN = `[...document.querySelectorAll("[data-anchor]")].map((one) => {
  const [name, r] = [one.getAttribute("data-anchor"), one.getBoundingClientRect()];
  return /^(chord|lyrics|text|dynamic)/.test(name) ? name + "/" + (r.width / r.height).toFixed(1) : name;
}).join(" ")`;
let undone = 0;
const FOCUSED = `(() => { const on = document.activeElement; return !!on && on !== document.body && !!on.closest("[data-keyflow-window]"); })()`;

async function walk(steps) {
  const { page, errors, close } = await browser();
  const evaluate = async (expression) => (await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result.value;
  let finger = false;
  const pressed = [];
  const key = async (name, held) => {
    const letter = name.length === 1;
    const text = name === "Enter" ? "\r" : letter && !(held & 6) ? name : undefined;
    const codes = { Enter: 13, Escape: 27, Tab: 9, Backspace: 8, Delete: 46, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40, Home: 36, End: 35, PageDown: 34 };
    const event = { key: held & 8 && letter ? name.toUpperCase() : name, modifiers: held, code: /^[a-z]$/i.test(name) ? `Key${name.toUpperCase()}` : undefined, windowsVirtualKeyCode: codes[name] ?? name.toUpperCase().charCodeAt(0) };
    await page("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", text, ...event });
    await page("Input.dispatchKeyEvent", { type: "keyUp", ...event });
  };
  // Drawn, and still the same a moment later.
  const drawn = async () => {
    let was = await evaluate(DRAWN);
    for (let turn = 0; turn < 40; turn += 1) {
      await wait(60);
      const now = await evaluate(DRAWN);
      if (now === was) return now;
      was = now;
    }
    return was;
  };
  let empty = null;
  let differs = null;
  // Undone to the chart as it began, then done again as many times.
  const back = async (most) => {
    if (empty === null) return;
    for (let more = 0; more < 3; more += 1) await key("Escape", 0);
    const whole = await drawn();
    let presses = 0;
    while (presses < most && (await evaluate(DRAWN)) !== empty) {
      for (let one = 0; one < 5; one += 1) await key("z", 2);
      presses += 5;
      await drawn();
    }
    if ((await drawn()) !== empty) differs = { key: "undo", said: `${presses} times undone, and not the empty chart:\n${await drawn()}\nEMPTY\n${empty}` };
    if (presses) undone += 1;
    if (file) console.log(`  undone ${presses} times, from\n${whole}\nto\n${await evaluate(DRAWN)}`);
    for (let one = 0; one < presses; one += 1) await key("z", 10);
    const again = await drawn();
    if (!differs && again !== whole) differs = { key: "redo", said: `done again it is another chart:\n${again}\nWAS\n${whole}` };
  };
  const take = async ([what, ...of]) => {
    if (what === "wait") return wait(of[0]);
    if (what === "empty") {
      empty = await drawn();
      return;
    }
    if (what === "back") return back(of[0]);
    if (what === "key") return key(...of);
    if (what === "type") {
      for (const letter of of[0]) await key(letter, 0);
      return;
    }
    if (what === "size") {
      finger = !!of[2];
      await page("Emulation.setDeviceMetricsOverride", { width: of[0], height: of[1], deviceScaleFactor: 1, mobile: finger });
      return page("Emulation.setTouchEmulationEnabled", { enabled: finger, maxTouchPoints: 5 });
    }
    const at = await evaluate(SPOT(of[0], of[1]));
    if (!at) {
      if (file) console.log(`  nothing to press: ${of[0]}`);
      return;
    }
    if (file) console.log(`  pressed ${at.what}`);
    pressed.push(at.what);
    for (let count = 1; count <= of[2]; count += 1) {
      if (finger) {
        await page("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y }] });
        await page("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      } else {
        const mouse = { x: at.x, y: at.y, button: "left", clickCount: count };
        await page("Input.dispatchMouseEvent", { type: "mousePressed", ...mouse });
        await page("Input.dispatchMouseEvent", { type: "mouseReleased", ...mouse });
      }
    }
  };
  try {
    await take(steps[0]?.[0] === "size" ? steps[0] : ["size", 1440, 900, 0]);
    await page("Page.navigate", { url: `${origin}/?fixture` });
    const opened = Date.now() + 40000;
    while (!(await evaluate(`!!document.querySelector('[data-anchor][data-kind="bar"], [data-keyflow-window="home"] button')`))) {
      if (Date.now() > opened) return { key: "never-opened", said: errors.join("\n") || "no chart", at: 0 };
      await wait(100);
    }
    await wait(400);
    let focused = await evaluate(FOCUSED);
    for (const [at, step] of steps.entries()) {
      const name = step.join(" ");
      const began = Date.now();
      try {
        const long = step[0] === "back" || step[0] === "empty";
        const allowed = long ? 60000 : SLOW + (step[0] === "wait" ? step[1] : 0);
        await within(take(step), long ? 60000 : 15000);
        await within(evaluate("new Promise((ok) => requestAnimationFrame(() => setTimeout(ok)))"), 15000);
        const took = Date.now() - began;
        if (!errors.length && took > allowed) return { key: "slow", said: `${name} took ${took} ms`, at };
      } catch (why) {
        if (!(why instanceof Hung)) throw why;
        return { key: "hung", said: errors.join("\n") || `${name}: no answer for 15 s`, at };
      }
      if (errors.length) {
        const place = errors.join("\n").match(/panicked at ([^\s]+?:\d+)/);
        return { key: place ? place[1] : errors[0].slice(0, 80), said: errors.join("\n").slice(0, 1500), at };
      }
      if (differs) return { ...differs, at };
      let now = await evaluate(FOCUSED);
      // What gives it back may take a frame or two.
      for (let turn = 0; focused && !now && turn < 20; turn += 1) {
        await wait(25);
        now = await evaluate(FOCUSED);
      }
      // Tab past the last of the page goes to the browser itself.
      const left = step[0] === "key" && step[1] === "Tab";
      if (focused && !now && !left) return { key: `focus:${step[0]}`, said: `the keyboard goes nowhere after ${name}; pressed ${pressed.slice(-4).join(" | ")}`, at };
      focused = now;
    }
    return null;
  } finally {
    await close();
  }
}

// The fewest steps that still end in `fault`, looked for until `until`.
async function fewest(steps, fault, until) {
  steps = steps.slice(0, fault.at + 1);
  for (let size = Math.ceil(steps.length / 2); size >= 1 && Date.now() < until; size = size === 1 ? 0 : Math.ceil(size / 2)) {
    for (let from = 0; from < steps.length - 1 && Date.now() < until;) {
      if (from === 0 && size === 1) {
        // The size it's opened at stays.
        from = 1;
        continue;
      }
      const fewer = [...steps.slice(0, from), ...steps.slice(from + size)];
      const found = await walk(fewer);
      if (found?.key === fault.key) steps = fewer.slice(0, found.at + 1);
      else from += size;
    }
  }
  return steps;
}

const print = (fault, steps, seed) => console.log(`FAULT ${fault.key} (seed ${seed})\n    ${fault.said.replaceAll("\n", "\n    ")}\n  STEPS\n    ${steps.map((step) => JSON.stringify(step)).join("\n    ")}\n  END`);
let faults = 0;
if (file) {
  const steps = (await readFile(file, "utf8")).split("\n").filter((line) => line.trim()).map((line) => JSON.parse(line));
  const fault = await walk(steps);
  if (fault) print(fault, steps, "given");
  faults = fault ? 1 : 0;
  console.log(`walked ${steps.length} steps: ${faults} faults`);
} else {
  const until = Date.now() + Number(seconds) * 1000;
  const found = new Set();
  let seed = Number(first);
  let walked = 0;
  do {
    const steps = stepsOf(seed);
    const fault = await walk(steps);
    walked += fault ? fault.at + 1 : steps.length;
    if (fault && !found.has(fault.key)) {
      found.add(fault.key);
      print(fault, await fewest(steps, fault, Date.now() + 60000), seed);
    }
    seed += 1;
  } while (Date.now() < until);
  faults = found.size;
  console.log(`walked ${walked} steps, to seed ${seed}: ${faults} faults (${undone} times back)`);
}
server?.close();
process.exit(faults ? 1 : 0);
