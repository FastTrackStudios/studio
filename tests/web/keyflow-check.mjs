// Keyflow's web build in headless Chrome (docs/apps.md, "Web"): the bundle
// served at the root of its own origin, as keyflow.fasttrackstudio.app is
// (`/` is the app), opened on the made-up charts at a phone's width (portrait
// and turned), a tablet's and a desktop's. What it holds it to:
//
//  - a chart is engraved, and the console stays free of errors;
//  - under 700 px wide (a phone, or a narrow window) the chart is what's seen:
//    it fills the width and most of the height under the bars, and is really
//    on top there (`elementFromPoint`), not under a panel; no control of the
//    bars is clipped by the window, overlapped by another, or smaller than
//    40 px; the palette, the Text and the Inspector each open over the chart
//    as a sheet (one at a time) and close again, the selected beat in sight
//    above it; a tap on a beat selects it; a swipe scrolls the chart and
//    selects nothing; a window made shorter (a keyboard) keeps the caret's
//    line in view;
//  - wider, the sidebars never take more of the window than the chart (700
//    to 1100 px), and the desktop's stay as they were laid out;
//  - turned or resized, the arrangement follows the width at once.
//
// Screenshots go to the shots folder.
//
//   node tests/web/keyflow-check.mjs <public dir | http://…> [shots dir]

import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { browser, check, results, serve } from "./hub-check.mjs";

const root = process.argv[2];
const shots = process.argv[3] ?? join(tmpdir(), "keyflow-web-shots");
if (!root) {
  console.error("usage: node tests/web/keyflow-check.mjs <public dir | http://…> [shots dir]");
  process.exit(2);
}
const sizes = [
  { name: "phone", width: 390, height: 844, mobile: true, scale: 2 },
  { name: "landscape", width: 844, height: 390, mobile: true, scale: 2 },
  { name: "tablet", width: 820, height: 1180, mobile: true, scale: 2 },
  { name: "desktop", width: 1440, height: 900, mobile: false, scale: 1 },
];
const PHONE_UNDER = 700;
const TOUCH = 40;
const wait = (ms) => new Promise((ok) => setTimeout(ok, ms));

async function walk(origin, size) {
  const { page, errors, close } = await browser();
  const at = (what) => `${size.name}: ${what}`;
  const evaluate = async (expression) => (await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result.value;
  const until = async (expression, ms = 20000) => {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      if (await evaluate(`!!(${expression})`)) return true;
      await wait(100);
    }
    return false;
  };
  const shot = async (name) => {
    const { data } = await page("Page.captureScreenshot", { format: "png" });
    await writeFile(join(shots, `${size.name}-${name}.png`), Buffer.from(data, "base64"));
  };
  // The rectangle of the first element `selector` finds, as the page lays it out now.
  const rect = (selector) =>
    evaluate(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) return null; const r = e.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height, right: r.right, bottom: r.bottom }; })()`);
  const present = (selector) => evaluate(`!!document.querySelector(${JSON.stringify(selector)})`);
  const middle = (r) => ({ x: r.x + r.w / 2, y: r.y + r.h / 2 });
  // A press as the device makes it: a finger's tap on a phone or a tablet, the mouse's click on a desktop.
  const tap = async ({ x, y }) => {
    try {
      if (size.mobile) {
        // A finger down and up (the browser makes the click of it, as it does for a person).
        await page("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
        await wait(40);
        await page("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      } else {
        for (const type of ["mousePressed", "mouseReleased"]) await page("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
      }
    } catch {
      // A press outside the window: nothing was pressed.
    }
    await wait(400);
  };
  const tapOn = async (selector) => {
    const r = await rect(selector);
    if (!r) return false;
    await tap(middle(r));
    return true;
  };
  const resize = async (width, height) => {
    await page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: size.scale, mobile: size.mobile });
    await wait(900);
  };
  // What the window is: its page's width and height, and the chart's rectangle.
  const engraved = `[...document.querySelectorAll('[data-slot-centre="chart"] svg, [data-slot-centre="chart"] canvas, [data-engraved-page] svg, [data-engraved-page] canvas')].some((e) => e.getBoundingClientRect().height > 100)`;
  // The chart's own picture: where a press on it lands.
  const chartAt = async () => {
    const r = await rect("[data-engraved-press]");
    const view = await rect("[data-engraved-page]");
    return { r, view };
  };
  // What the bars hold: every control, with its rectangle.
  const controls = () =>
    evaluate(`(() => {
      const selector = "[data-phone], [data-title-button], [data-tool], [data-title-group], [data-mix]";
      return [...document.querySelectorAll(selector)]
        .filter((e) => e.offsetParent !== null || getComputedStyle(e).position === "fixed")
        .map((e) => { const r = e.getBoundingClientRect(); return { name: e.dataset.phone || e.dataset.titleButton || e.dataset.tool || e.dataset.titleGroup || (e.dataset.mix !== undefined ? "mix" : "?"), x: r.x, y: r.y, w: r.width, h: r.height, right: r.right, bottom: r.bottom }; })
        .filter((r) => r.w > 0 && r.h > 0);
    })()`);
  const overlaps = (list) => {
    const found = [];
    for (let i = 0; i < list.length; i++)
      for (let j = i + 1; j < list.length; j++) {
        const a = list[i], b = list[j];
        const w = Math.min(a.right, b.right) - Math.max(a.x, b.x), h = Math.min(a.bottom, b.bottom) - Math.max(a.y, b.y);
        if (w > 1 && h > 1) found.push(`${a.name}/${b.name}`);
      }
    return found;
  };
  // Controls nested in one another (a group and its buttons) are one control.
  const apart = (list) => {
    const nests = (a, b) => a.x <= b.x + 1 && a.right >= b.right - 1 && a.y <= b.y + 1 && a.bottom >= b.bottom - 1;
    return list.filter((a) => !list.some((b) => b !== a && nests(a, b) && (b.w > a.w || b.h > a.h)) && !list.some((b) => b !== a && nests(b, a) && (b.w > a.w || b.h > a.h)));
  };
  // What's on top at the middle of what the chart shows.
  const chartOnTop = async () => {
    const { r, view } = await chartAt();
    if (!r || !view) return false;
    const top = Math.max(view.y, 0), bottom = Math.min(view.bottom, await evaluate("innerHeight"));
    const left = Math.max(view.x, 0), right = Math.min(view.right, await evaluate("innerWidth"));
    if (bottom - top < 20 || right - left < 20) return false;
    return evaluate(`(() => { const e = document.elementFromPoint(${(left + right) / 2}, ${(top + bottom) / 2}); return !!e && (!!e.closest("[data-engraved-press]") || !!e.closest("[data-engraved-page]")); })()`);
  };
  const selectedStatus = () => evaluate(`document.querySelector("[data-notation-status]")?.dataset.notationStatus ?? ""`);
  const selectedMark = () => rect('[data-mark^="selected"]');
  // The scroller of the chart: what the swipe moves.
  const scroller = `(() => { let e = document.querySelector("[data-engraved-press]"); while (e && !(e.scrollHeight > e.clientHeight + 2 && /auto|scroll/.test(getComputedStyle(e).overflowY))) e = e.parentElement; return e; })()`;
  const scrolled = () => evaluate(`(() => { const e = ${scroller}; return e ? e.scrollTop : -1; })()`);
  const swipe = async (distance) => {
    const { view } = await chartAt();
    const x = view.x + view.w / 2, y = Math.max(view.y, 0) + Math.min(view.h, (await evaluate("innerHeight")) - view.y) * 0.7;
    // A finger down, moved up or down in steps, and lifted.
    await page("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
    const steps = 12;
    for (let i = 1; i <= steps; i++) {
      await wait(16);
      await page("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y: y + (distance * i) / steps }] });
    }
    await page("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await wait(600);
  };

  try {
    if (size.mobile) await page("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await page("Emulation.setDeviceMetricsOverride", { width: size.width, height: size.height, deviceScaleFactor: size.scale, mobile: size.mobile });
    await page("Page.navigate", { url: `${origin}/?fixture` });
    check(at("the window opens"), await until(`document.querySelector("[data-keyflow-window]")`, 40000));
    check(at("a chart is engraved"), await until(engraved));
    await until(`document.querySelector("[data-anchor]")`);
    await wait(700);
    await shot("chart");

    const phone = size.width < PHONE_UNDER;
    const iw = await evaluate("innerWidth"), ih = await evaluate("innerHeight");
    check(at("nothing is wider than the page"), await evaluate("document.documentElement.scrollWidth <= innerWidth"));
    check(at("the chart is on top where it's shown"), await chartOnTop());

    const bars = await controls();
    const clipped = bars.filter((c) => c.x < -1 || c.y < -1 || c.right > iw + 1 || c.bottom > ih + 1).map((c) => c.name);
    check(at("no control is clipped by the window"), clipped.length === 0, clipped.join(", "));
    const top = apart(bars);
    check(at("no control overlaps another"), overlaps(top).length === 0, overlaps(top).join(", "));

    if (phone) {
      const { r, view } = await chartAt();
      check(at("the chart fills the width"), !!view && view.w >= iw * 0.95, view && `${view.w} of ${iw}`);
      const barBottom = (await rect("[data-phone-bar]"))?.bottom ?? 0;
      const seen = view ? Math.min(view.bottom, ih) - Math.max(view.y, 0) : 0;
      check(at("the chart is most of the area under the bars"), !!view && barBottom > 0 && seen >= (ih - barBottom) * 0.9, `${Math.round(seen)} of ${Math.round(ih - barBottom)} under the bars at ${Math.round(barBottom)}`);
      check(at("the chart is engraved for the width (no sideways reading)"), await evaluate(`(() => { const e = ${scroller}; return !e || e.scrollWidth <= e.clientWidth + 1; })()`));
      const small = bars.filter((c) => c.w < TOUCH - 0.5 || c.h < TOUCH - 0.5).map((c) => `${c.name} ${Math.round(c.w)}x${Math.round(c.h)}`);
      check(at(`every control is ${TOUCH} px at least`), small.length === 0 && bars.length > 0, small.join(", "));
      for (const name of ["home", "chart", "play", "palette", "text", "inspector", "tempo", "key"]) check(at(`${name} is reachable`), bars.some((c) => c.name === name));
      check(at("the input mode is reachable"), bars.filter((c) => c.name === "input").length === 3);

      // A tap on a chord selects its beat.
      const chord = await rect('[data-anchor][data-kind="chord"][data-bar="3"]');
      const chordBar = 3;
      const before = await selectedStatus();
      if (chord) await tap(middle(chord));
      const status = await selectedStatus();
      check(at("a tap on a beat selects it"), !!chord && status !== before && /Bar 3/.test(status) && !!(await selectedMark()), status);

      // A swipe scrolls the chart and leaves the selection alone.
      const was = await scrolled();
      await swipe(-260);
      const now = await scrolled();
      check(at("a swipe scrolls the chart"), now > was, `${was} → ${now}`);
      check(at("and selects nothing, drags nothing"), (await selectedStatus()) === status, await selectedStatus());
      await swipe(260);
      // Selected again, in sight, before the sheets.
      if (chord) {
        const again = await rect('[data-anchor][data-kind="chord"][data-bar="3"]');
        if (again) await tap(middle(again));
      }

      for (const name of ["palette", "text", "inspector"]) {
        await tapOn(`[data-phone="${name}"]`);
        const sheet = await rect(`[data-sheet="${name}"]`);
        check(at(`${name} opens as a sheet`), !!sheet);
        if (!sheet) continue;
        check(at(`the ${name} sheet is at the foot, over the chart only`), Math.abs(sheet.bottom - ih) <= 1 && sheet.h >= 150 && sheet.h <= ih * 0.6, `${Math.round(sheet.h)} at ${Math.round(sheet.y)}`);
        check(at(`${name}: one sheet at a time`), (await evaluate(`document.querySelectorAll("[data-sheet]").length`)) === 1);
        const { view } = await chartAt();
        check(at(`${name}: the chart keeps room above it`), !!view && view.bottom <= sheet.y + 1 && view.h >= 140, view && `${Math.round(view.h)}`);
        const mark = await selectedMark();
        check(at(`${name}: the selected beat is in sight above it`), !!mark && !!view && mark.y >= view.y - 1 && mark.bottom <= sheet.y + 1, mark && `at ${Math.round(mark.y)}–${Math.round(mark.bottom)}, sheet at ${Math.round(sheet.y)}`);
        check(at(`${name}: the chart is still on top above it`), await chartOnTop());
        const inside = (await controls()).filter((c) => c.y >= sheet.y - 1 && c.name !== "close");
        const inSheet = inside.filter((c) => c.w < TOUCH - 0.5 || c.h < TOUCH - 0.5);
        if (name !== "text") check(at(`${name}: its buttons are ${TOUCH} px at least`), inSheet.length === 0, inSheet.map((c) => c.name).join(", "));
        await shot(`sheet-${name}`);
      }
      // The palette's press shows its result on the chart above.
      await tapOn(`[data-phone="palette"]`);
      await tapOn(`[data-phone="palette"]`);
      check(at("the same button again closes the sheet"), !(await present("[data-sheet]")));
      const chords = () => evaluate(`[...document.querySelectorAll('[data-anchor][data-kind="chord"], [data-anchor][data-kind="dynamic"]')].map((e) => e.getAttribute("aria-label")).join("|")`);
      // Bar 3 is a section's repeat of bar 1: the chart refuses a chord there, and says so where it's seen.
      await tapOn(`[data-phone="palette"]`);
      await tapOn(`[data-palette="chord.degree-5"]`);
      const said = await evaluate(`document.querySelector("[data-phone-said]")?.innerText ?? ""`);
      check(at("a refused press says why, above the sheet"), said.length > 0 && (await rect("[data-phone-said]")).bottom <= (await rect('[data-sheet="palette"]')).y + 1, said);
      await tapOn(`[data-phone="close"]`);
      let wrote = false, shownAbove = false, where = "";
      const tried = [];
      for (const bar of [8, 12, 16, 11, 15, 20]) {
        await evaluate(`document.querySelector('[data-anchor][data-kind="bar"][data-bar="${bar}"]')?.scrollIntoView({ block: "center" })`);
        await wait(300);
        const target = await rect(`[data-anchor][data-kind="chord"][data-bar="${bar}"]`) ?? (await rect(`[data-anchor][data-kind="bar"][data-bar="${bar}"]`));
        if (!target) continue;
        await tap(middle(target));
        await tapOn(`[data-phone="palette"]`);
        const had = await chords();
        // The sheet is scrolled to the cell, as a thumb would.
        await evaluate(`document.querySelector('[data-palette="mark.dynamic.ff"]')?.scrollIntoView({ block: "center" })`);
        await wait(200);
        const cell = await tapOn(`[data-palette="mark.dynamic.ff"]`);
        tried.push(`${bar}:${cell ? "" : "nocell "}${(await selectedStatus()).replace(/^.*· /, "")}${(await evaluate(`document.querySelector("[data-phone-said]")?.innerText ?? ""`)).slice(0, 30)}`);
        if ((await chords()) !== had) {
          wrote = true;
          const pressed = await rect(`[data-sheet="palette"]`);
          const picked = await selectedMark();
          const above = (await chartAt()).view;
          shownAbove = !!picked && !!pressed && !!above && picked.bottom <= pressed.y + 1 && picked.y >= above.y - 1;
          where = `bar ${bar}: beat at ${picked && Math.round(picked.y)}–${picked && Math.round(picked.bottom)}, chart ${above && Math.round(above.y)}–${above && Math.round(above.bottom)}, sheet at ${pressed && Math.round(pressed.y)}`;
          break;
        }
        await tapOn(`[data-phone="close"]`);
      }
      check(at("a palette press marks the chart, the beat in sight above the sheet"), wrote && shownAbove, wrote ? where : `no bar took the mark: ${tried.join("; ")}`);
      await shot("palette-pressed");
      await tapOn(`[data-phone="close"]`);
      check(at("the close button closes it"), !(await present("[data-sheet]")));

      // The Text sheet and a keyboard: a window made shorter keeps the caret's line in view.
      await tapOn(`[data-phone="text"]`);
      const editor = await rect('[data-panel="text"]');
      check(at("the Text sheet holds the editor"), !!editor && editor.h > 80, editor && `${Math.round(editor.h)}`);
      const caret = (await rect('[data-panel="text"] [contenteditable]')) ?? (await rect('[data-panel="text"] textarea'));
      if (caret) {
        await tap({ x: caret.x + 40, y: caret.y + Math.min(caret.h - 10, 120) });
        await page("Input.dispatchKeyEvent", { type: "keyDown", key: "End", code: "End", windowsVirtualKeyCode: 35 });
        await page("Input.dispatchKeyEvent", { type: "keyUp", key: "End", code: "End", windowsVirtualKeyCode: 35 });
        await resize(size.width, 520);
        const line = await evaluate(`(() => { const s = getSelection(); if (!s || !s.rangeCount) return null; const rects = s.getRangeAt(0).getClientRects(); const r = rects[0] ?? s.getRangeAt(0).startContainer.parentElement?.getBoundingClientRect(); return r ? { y: r.y, bottom: r.bottom } : null; })()`);
        const shorter = await rect('[data-sheet="text"]');
        check(at("with a keyboard's height gone, the sheet fits what's left"), !!shorter && shorter.bottom <= 520 + 1 && shorter.y >= 0, shorter && `${Math.round(shorter.y)}–${Math.round(shorter.bottom)}`);
        check(at("and the caret's line is in view"), !line || (line.y >= 0 && line.bottom <= 520), JSON.stringify(line));
        await shot("keyboard");
        await resize(size.width, size.height);
      }
      await tapOn(`[data-phone="close"]`);

      // Home, and back to the chart.
      await tapOn(`[data-phone="home"]`);
      check(at("Home is reached and lists the charts"), await until(`document.querySelector("[data-home]") && document.querySelector("[data-library-chart]")`, 5000));
      await shot("home");
      await tapOn(`[data-library-chart]`);
      check(at("a chart pressed opens"), await until(`document.querySelector("[data-engraved-page]") && document.querySelector("[data-phone=palette]")`, 8000));
    } else {
      const { view } = await chartAt();
      const sidebars = await evaluate(`[...document.querySelectorAll('[data-slot="left"], [data-slot="right"]')].map((e) => e.getBoundingClientRect().width)`);
      const taken = sidebars.reduce((a, b) => a + b, 0);
      check(at("the chart has the largest share of the window"), !!view && view.w > iw / 2 && view.w > taken, `${Math.round(view?.w)} of ${iw}, sidebars ${sidebars.map(Math.round)}`);
      check(at("it is no sheet's and no phone bar's here"), !(await present("[data-sheet]")) && !(await present("[data-phone-bar]")));
      if (size.width >= 1300) {
        check(at("both sidebars stand as laid out"), (await evaluate(`document.querySelectorAll('[data-slot="left"], [data-slot="right"]').length`)) === 2);
      }
      // Pressing the panels' buttons keeps it so.
      for (const name of ["text", "inspector", "palette"]) {
        await tapOn(`[data-title-button="${name}"]`);
        const now = await chartAt();
        const widths = await evaluate(`[...document.querySelectorAll('[data-slot="left"], [data-slot="right"]')].map((e) => e.getBoundingClientRect().width)`);
        check(at(`after ${name}, the chart still has the largest share`), !!now.view && now.view.w > iw / 2, `${Math.round(now.view?.w)} of ${iw}, sidebars ${widths.map(Math.round)}`);
      }
      await shot("panels");
    }

    // Turned or resized: the arrangement follows the width, live.
    const flipped = size.name === "tablet" ? [390, 844] : size.name === "desktop" ? [390, 844] : size.name === "phone" ? [844, 390] : [390, 844];
    await resize(...flipped);
    const phoneNow = flipped[0] < PHONE_UNDER;
    check(at(`resized to ${flipped.join("x")}, the arrangement follows`), await until(phoneNow ? `document.querySelector("[data-phone-bar]")` : `!document.querySelector("[data-phone-bar]") && document.querySelector('[data-slot="left"], [data-slot="right"]')`, 5000));
    await wait(700);
    check(at(`resized to ${flipped.join("x")}, a chart is still engraved and on top`), (await until(engraved, 8000)) && (await chartOnTop()));
    await shot(`resized-${flipped.join("x")}`);
    await resize(size.width, size.height);
    check(at("and back again"), await until(size.width < PHONE_UNDER ? `document.querySelector("[data-phone-bar]")` : `!document.querySelector("[data-phone-bar]")`, 5000));
  } finally {
    await shot("last").catch(() => {});
    check(at("the console has no errors"), errors.length === 0, errors.slice(0, 5).join(" | "));
    await close();
  }
}

await mkdir(shots, { recursive: true });
const server = root.startsWith("http") ? null : await serve(root);
const origin = server ? `http://127.0.0.1:${server.address().port}` : root;
// Each width in a browser of its own, side by side.
await Promise.all(sizes.map((size) => walk(origin, size).catch((why) => check(`${size.name}: the walk went through`, false, String(why?.stack ?? why).split("\n").slice(0, 3).join(" | ")))));
server?.close();
const failed = results.filter((result) => !result.passed).length;
console.log(`${results.length - failed}/${results.length} passed; shots in ${shots}`);
process.exit(failed ? 1 : 0);
