// Keyflow edited by finger, in headless Chrome with touch events, at a phone's
// size and a tablet's at once: the bar at the chart's foot (every key 44 px,
// the bar edited clear of it), tapping, extending and the handles, the chord
// pad and a chord carried to another beat, notes by tap, by the loupe and by
// the piano, two- and three-finger undo and redo, a pinch, and a swipe that
// only scrolls. Screenshots go to the shots folder.
//
//   node tests/web/keyflow-touch.mjs <public dir> <shots dir> [phone|tablet]

import { mkdir, writeFile } from "node:fs/promises"; import { join } from "node:path";
import { browser, serve } from "./hub-check.mjs";

const [, , root, out, only] = process.argv; await mkdir(out, { recursive: true });
const server = await serve(root), origin = `http://127.0.0.1:${server.address().port}`, wait = (ms) => new Promise((ok) => setTimeout(ok, ms));
let bad = 0;
const run = async ([name, width, height]) => {
  const phone = Math.min(width, height) < 600;
  const { page, errors, close } = await browser();
  const check = (what, ok, more = "") => { if (!ok) bad++; console.log(ok ? "ok  " : "FAIL", name, what, ok ? "" : more); };
  const ev = async (e) => (await page("Runtime.evaluate", { expression: e, returnByValue: true, awaitPromise: true })).result.value;
  const until = async (e, ms = 15000) => { for (const end = Date.now() + ms; Date.now() < end; await wait(60)) if (await ev(`!!(${e})`)) return true; return false; };
  const shot = async (n) => writeFile(join(out, `${name}-${n}.png`), Buffer.from((await page("Page.captureScreenshot", { format: "png" })).data, "base64"));
  const touch = (type, points) => page("Input.dispatchTouchEvent", { type, touchPoints: points.map(([x, y], id) => ({ x, y, id })) });
  const tap = async (x, y) => { await touch("touchStart", [[x, y]]); await wait(30); await touch("touchEnd", []); await wait(250); };
  const rect = (s) => ev(`(() => { const e = document.querySelector(${JSON.stringify(s)}); if (!e) return null; const r = e.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height, cx: r.x + r.width / 2, cy: r.y + r.height / 2 }; })()`);
  const on = async (s) => { const r = await rect(s); if (!r) { check(`there is ${s}`, false); return; } await tap(r.cx, r.cy); };
  const row = async (id) => { await ev(`document.querySelector('[data-menu-row="${id}"]')?.scrollIntoView({ block: "center" })`); await on(`[data-menu-row="${id}"]`); };
  const key = (k) => on(`[data-touch-key="${k}"]`);
  const lit = (k) => ev(`document.querySelector('[data-touch-key="${k}"]')?.dataset.lit === "true"`);
  const count = (kind) => ev(`document.querySelectorAll('[data-anchor][data-kind="${kind}"]').length`);
  const names = (kind) => ev(`[...document.querySelectorAll('[data-anchor][data-kind="${kind}"]')].map((e) => e.getAttribute("aria-label")).join("|")`);
  const drawn = () => until(`document.querySelector('[data-engraved-drawing="false"]')`);
  const status = () => ev(`(() => { const t = document.body.innerText.match(/Bars? \\d+(( to |, |–)[^\\n]*)?|\\d+\\.\\d\\.\\d\\d(–[\\d.]+)?/g); return t ? t.at(-1) : ""; })()`);
  const scroll = () => ev(`(() => { let e = document.querySelector("[data-engraved-press]"); while (e && !/auto|scroll/.test(getComputedStyle(e).overflowY)) e = e.parentElement; return e ? [e.scrollLeft, e.scrollTop] : null; })()`);
  // Held, dragged, looked at while held, lifted.
  const hold = async (x, y, dx, dy, look) => {
    await touch("touchStart", [[x, y]]); await wait(320);
    for (let i = 1; i <= 8; i++) { await touch("touchMove", [[x + (dx * i) / 8, y + (dy * i) / 8]]); await wait(16); }
    await wait(120); const seen = look ? await look() : null;
    await touch("touchEnd", []); await wait(350); await drawn(); return seen;
  };
  const told = () => ev(`document.querySelector("[data-touch-told]")?.innerText.replace("\\n", " | ") ?? ""`);
  // The shell never moves: dragged and flung from `points`, only what is inside it scrolls. A drag
  // nothing can scroll is stopped before the browser has it (Safari slides the page by it), and
  // one on a list or the chart isn't.
  const still = async (where, points) => {
    await ev(`(() => { const boxes = () => { const v = visualViewport, d = document.scrollingElement; return [d.scrollLeft, d.scrollTop, scrollX, scrollY, v.offsetLeft, v.offsetTop, v.scale, ...[...document.querySelectorAll("[data-keyflow-window], .as-topbar, .as-foot, [data-touch-bar], [data-phone='transport-row']")].flatMap((e) => { const r = e.getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; })]; };
      const s = window.__still = { first: boxes(), most: 0, frames: 0, on: true }; const tick = () => { if (!s.on) return; const now = boxes(); s.frames++; s.most = now.length === s.first.length ? Math.max(s.most, ...now.map((n, i) => Math.abs(n - s.first[i]))) : 9999; requestAnimationFrame(tick); }; tick();
      window.__stopped ??= (addEventListener("touchmove", (e) => { window.__was = e.defaultPrevented; }, { passive: true }), 1); })()`);
    const stops = [];
    for (const [x, y, dx, dy] of points) {
      await touch("touchStart", [[x, y]]); for (let i = 1; i <= 8; i++) { await touch("touchMove", [[x + (dx * i) / 8, y + (dy * i) / 8]]); await wait(12); }
      await touch("touchEnd", []); await wait(400); stops.push(await ev("window.__was"));
    }
    const s = await ev("(() => { __still.on = false; return __still; })()"); check(`${where}: the shell doesn't move by a pixel`, s.frames > 10 && s.most === 0, JSON.stringify(s)); return stops;
  };
  const step = async (what, f) => { try { await f(); } catch (e) { check(what, false, String(e).slice(0, 200)); } };
  try {
    await page("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
    await page("Page.navigate", { url: `${origin}/editor?fixture` });
    await until(`document.querySelector('[data-library-kind="chart"], [data-engraved-press]')`, 30000);
    if (phone) {
      const mid = height / 2, top = await still("Home", [[width / 2, mid, 0, -mid * 0.8], [width / 2, mid, 0, mid * 0.8], [width / 2, 20, 0, mid], [width / 2, height - 20, 0, -mid]]);
      check("a drag on the header or the foot goes nowhere", top[2] && top[3], String(top));
      await on('[data-action="chart.paste"]'); await until('document.querySelector("[data-paste]")'); await still("a dialog", [[width / 2, 12, 0, mid], [width / 2, height - 8, 0, -mid]]); await on("[data-paste-cancel]"); await wait(200);
    }
    if (phone) await on('[data-library-chart="Paper Boats"], [data-library-kind="chart"]');
    await until(`document.querySelector('[data-anchor][data-kind="bar"]')`, 30000); await wait(500);
    const bar = (n) => rect(`[data-anchor][data-kind="bar"][data-bar="${n}"]`);
    if (phone) {
      // The chart turns whole pages: past half of one it goes on however slowly the finger came (on a loaded machine), short of that it settles back.
      const at = await scroll(), went = await still("a chart", [[width / 2, height * 0.72, 0, -height * 0.62], [width / 2, height - 12, 0, -height * 0.4]]);
      check("the chart scrolls inside it", !went[0] && (await scroll())[1] > at[1], `${went} ${at} ${await scroll()}`); check("a drag on the transport goes nowhere", went[1]);
      // A finger's first pixel goes any way: the swipe is still the chart's.
      const crooked = await scroll(); await ev("window.__was = false"); await touch("touchStart", [[width / 2, height * 0.4]]); await touch("touchMove", [[width / 2 + 2, height * 0.4]]); const first = await ev("window.__was"); for (let i = 1; i <= 8; i++) { await touch("touchMove", [[width / 2 + 2, height * (0.4 + i * 0.06)]]); await wait(12); } await touch("touchEnd", []); await wait(700);
      check("a swipe that starts crooked scrolls all the same", !first && (await scroll())[1] < crooked[1], `${first} ${crooked} ${await scroll()}`);
      await touch("touchStart", [[width / 2, height * 0.4]]); for (let i = 1; i <= 8; i++) { await touch("touchMove", [[width / 2, height * (0.4 + i * 0.06)]]); await wait(12); } await touch("touchEnd", []); await wait(900);
    }
    if (phone) { await shot("0-reading"); await on('[data-phone="edit"]'); check("the pencil opens what is written with", await until(`document.querySelector('[data-touch-bar="Write"] [data-touch-key="kind-Chords"][data-lit="true"]')`)); await wait(200); await shot("0-write"); await key("pane-Select"); } else { const b = await bar(2); await tap(b.x + b.w * 0.6, b.cy); }
    check("the bar is at the foot", await until(`document.querySelector('[data-touch-bar="Select"]')`)); await wait(400); await shot("1-select");
    if (!phone && width < height) {
      const wide = async () => (await rect("[data-touch-bar]")).w > width * 0.95;
      check("the palette gives its room to the chart", await wide()); const inside = await ev(`(() => { const e = document.querySelector('[data-title-button="palette"]'), r = e.getBoundingClientRect(); return [r.x + 2, r.right - 2].every((x) => e.contains(document.elementFromPoint(x, r.y + r.height / 2))); })()`); check("the palette's button is clear of the transport", inside); await on('[data-title-button="palette"]'); await wait(400);
      check("its button brings it back", !(await wide())); await on('[data-title-button="palette"]'); await wait(400);
      check("and puts it away", await wide()); await drawn();
    }
    const keys = await ev(`[...document.querySelectorAll("[data-touch-key]")].map((e) => { const r = e.getBoundingClientRect(); return [e.dataset.touchKey, Math.round(r.width * 10) / 10, r.height, r.right]; })`);
    const small = keys.filter((k) => k[1] < 43.9 || k[2] < 44); check("select: every key is 44 px", !small.length, JSON.stringify(small));
    check("nothing wider than the page", keys.every((k) => k[3] <= width + 0.5));
    await step("selecting", async () => {
      const b = await bar(2); await tap(b.x + b.w * 0.55, b.cy); await wait(200);
      check("a tap selects, with handles", (await status()) !== "" && !!(await rect('[data-touch="handle-last"]')), await status());
      const h = await rect('[data-touch="handle-last"]'), to = await bar(3);
      await touch("touchStart", [[h.cx, h.y + h.h - 3]]); await wait(40);
      for (let i = 1; i <= 8; i++) { await touch("touchMove", [[h.cx + ((to.x + to.w * 0.8 - h.cx) * i) / 8, h.y + h.h]]); await wait(16); }
      await touch("touchEnd", []); await wait(300); await shot("2-handles");
      check("a handle draws the selection to bar 3", /\b3\b/.test(await status()), await status());
      const far = await bar(4); await key("extend"); check("extend is lit", await lit("extend")); await tap(far.x + far.w * 0.6, far.cy);
      check("a tap extends to bar 4", /\b4\b/.test(await status()), await status()); await key("extend");
      // The finger's own pace: waiting for the page to answer each touch, a busy
      // page would make it rest first, and a finger that rested doesn't scroll.
      const before = await scroll(), sent = [touch("touchStart", [[width / 2, height * 0.5]])];
      for (let i = 1; i <= 10; i++) { sent.push(touch("touchMove", [[width / 2, height * 0.5 - i * 12]])); await wait(16); }
      sent.push(touch("touchEnd", [])); await Promise.all(sent);
      for (const end = Date.now() + 5000; Date.now() < end && (await scroll())[1] === before[1]; ) await wait(60);
      await wait(500); const said = await status();
      check("a swipe scrolls and selects nothing", (await scroll())[1] !== before[1] && /4/.test(said), `${before} ${await scroll()} ${said}`);
      await touch("touchStart", [[width / 2, height * 0.5]]); for (let i = 1; i <= 10; i++) { await touch("touchMove", [[width / 2, height * 0.5 + i * 14]]); await wait(16); } await touch("touchEnd", []); await wait(500);
    });
    await step("chords", async () => {
      await key("way"); await until(`document.querySelector('[data-touch-bar="Write"] [data-touch-key="kind-Chords"][data-lit="true"]')`); const b = await bar(2); await tap(b.x + 4, b.cy); await wait(150);
      const was = await names("chord");
      const tall = async () => (await rect("[data-touch-bar]")).h, stands = await tall();
      for (const k of ["degree-2", "sharp", "rest", "qualities", "quality-7", "qualities-more", "quality-9", "qualities", "rest"]) { await key(k); await drawn(); }
      check("a chord written, the caret goes on by itself a bar", await until(`/3\\.1\\.00/.test(document.querySelector("[data-touch-told]")?.innerText ?? "")`), await told());
      await key("bass"); check("the keys say the bass is next", /Choose the bass/.test(await told()), await told()); await key("degree-3"); await drawn(); await wait(200); await shot("3-chords");
      await key("rest"); await wait(150); check("the other keys take the first ones' place", !!(await rect('[data-touch-key="up"]')) && (await tall()) === stands, `${stands} ${await tall()}`);
      await key("rest"); await wait(150); const wide = await ev(`[...document.querySelectorAll("[data-touch-key]")].map((e) => { const r = e.getBoundingClientRect(); return [e.dataset.touchKey, r.width, r.height]; }).filter((k) => k[1] < 43.9 || k[2] < 44)`);
      check("chords: every key is 44 px", !wide.length, JSON.stringify(wide));
      const now = await names("chord"); check("the pad wrote #2m9/3", /#2m9\/3/.test(now), now.slice(0, 200));
      const c = await rect(`[data-anchor][data-kind="chord"][data-bar="2"]`), to = await bar(3);
      const seen = await hold(c.cx, c.cy, to.x + to.w * 0.55 - c.cx, 0, async () => { await shot("4-chord-carried"); return ev(`!!document.querySelector('[data-touch="goes"]') && !!document.querySelector('[data-touch="carried"]')`); });
      check("a chord held shows where it goes", seen); const moved = await names("chord"); check("and is moved there", moved !== now, moved.slice(0, 200));
      const low = Math.min(330, (await rect("[data-touch-bar]")).y - 14);
      const two = async (n) => { await touch("touchStart", [[width - 280, low], [width - 200, low], [width - 120, low]].slice(0, n)); await wait(40); await touch("touchEnd", []); await wait(400); await drawn(); };
      const chords = (want) => until(`[...document.querySelectorAll('[data-anchor][data-kind="chord"]')].map((e) => e.getAttribute("aria-label")).join("|") === ${JSON.stringify(want)}`, 5000);
      await two(2); check("two fingers undo the move in one step", await chords(now), (await names("chord")).slice(0, 200));
      await two(3); check("three fingers redo it", await chords(moved));
      for (let i = 0; i < 8 && (await names("chord")) !== was; i++) await two(2);
      check("and undo goes all the way back", (await names("chord")) === was);
    });
    // A chord's key held: its shapes, over the finger.
    await step("shapes", async () => {
      const b = await bar(2), was = await names("chord"), five = await rect('[data-touch-key="degree-5"]'), open = '[data-shapes="5"]';
      const says = (f) => ev(`(() => { const e = [...document.querySelectorAll("[data-shape]")], r = e.map((x) => x.getBoundingClientRect()); return (${f})(e, r); })()`);
      const held = async () => { await touch("touchStart", [[five.cx, five.cy]]); return until(`document.querySelector('${open}')`, 4000); };
      const gone = () => until(`!document.querySelector("[data-shapes]")`, 4000);
      const turned = async (from) => { await until(`[...document.querySelectorAll('[data-anchor][data-kind="chord"]')].map((e) => e.getAttribute("aria-label")).join("|") !== ${JSON.stringify(from)}`, 6000); await drawn(); return names("chord"); };
      const undo = async (to) => { await key("undo"); return until(`[...document.querySelectorAll('[data-anchor][data-kind="chord"]')].map((e) => e.getAttribute("aria-label")).join("|") === ${JSON.stringify(to)}`, 6000); };
      await tap(b.x + 4, b.cy); await drawn(); const stood = await scroll();
      check("a chord's key held opens its shapes", await held()); await shot("4-shapes");
      const box = await says(`(e, r) => ({ n: e.length, small: r.filter((x) => x.width < 43.9 || x.height < 44).length, out: r.filter((x) => x.x < 0 || x.y < 0 || x.right > innerWidth || x.bottom > innerHeight).length, top: Math.min(...r.map((x) => x.y)) })`);
      check("each a finger wide and on the page", box.n === 15 && !box.small && !box.out, JSON.stringify(box));
      const first = await says(`(e, r) => { const i = r.findIndex((x) => ${five.cx} >= x.x && ${five.cx} < x.right && ${five.y} - x.bottom < 12); return i < 0 ? "" : e[i].dataset.shape; }`);
      await touch("touchMove", [[five.cx, five.y - 30]]); check("what suits it is right over the finger, and lit when slid to", /7$/.test(first) && await until(`document.querySelector('[data-over="true"]')?.dataset.shape === ${JSON.stringify(first)}`, 3000), first);
      await touch("touchEnd", []); const put = await turned(was);
      check("lifted on it, it is written", put !== was && await gone(), put.slice(0, 200)); check("and the page stood still", String(await scroll()) === String(stood) && !(await ev("getSelection().toString()")));
      check("one undo takes it away", await undo(was), (await names("chord")).slice(0, 200));
      await tap(b.x + 4, b.cy); await drawn(); await held(); await touch("touchMove", [[five.cx, five.y - 30]]); await wait(60); await touch("touchMove", [[width / 2, box.top - 12]]); await wait(60); await touch("touchEnd", []);
      check("lifted outside, nothing is", (await gone()) && (await names("chord")) === was);
      await key("degree-5"); const plain = await turned(was);
      await held(); await touch("touchEnd", []); await wait(200); const sus = await rect('[data-shape$="sus4"]'); check("lifted on the key, they stay", !!sus);
      if (sus) await tap(sus.cx, sus.cy); const shaped = await turned(plain); check("and one pressed shapes the chord in hand", /sus4/.test(shaped) && shaped.split("|").length === plain.split("|").length, shaped.slice(0, 200));
      for (let i = 0; i < 6 && (await names("chord")) !== was; i++) { await key("undo"); await wait(250); await drawn(); }
      check("and undo goes back", (await names("chord")) === was);
    });
    await step("notes", async () => {
      const b0 = await bar(3); await tap(b0.x + b0.w * 0.3, b0.cy);
      await key("kind-Notes"); await until(`document.querySelector('[data-touch-key="kind-Notes"][data-lit="true"]')`); await wait(700); await drawn(); await shot("5-notes");
      const small = await ev(`[...document.querySelectorAll("[data-touch-key]")].map((e) => { const r = e.getBoundingClientRect(); return [e.dataset.touchKey, r.width, r.height]; }).filter((k) => k[1] < 43.9 || k[2] < 44)`);
      check("notes: every key is 44 px", !small.length, JSON.stringify(small));
      const foot = await rect("[data-touch-bar]"); let b = await bar(3); check("the bar edited is clear of the keys", b && b.y + b.h < foot.y && b.x > -2 && b.x < width, JSON.stringify([b, foot]));
      const across = () => ev(`(() => { const p = document.querySelector("[data-engraved-scroll]").getBoundingClientRect(), all = [...document.querySelectorAll('[data-anchor][data-kind="bar"]')].map((e) => e.getBoundingClientRect()), line = all.filter((r) => Math.abs(r.y - all[0].y) < 3); return Math.min(...line.map((r) => r.x)) >= p.x - 1 && Math.max(...line.map((r) => r.right)) <= p.right + 1; })()`);
      check("until a note is put, the whole line is across the view", await across());
      await key("length-Eighth"); check("the eighth is lit", await lit("length-Eighth"));
      await drawn(); await wait(300); const had = await names("note"); await tap(b.x + 12, b.y + b.h / 2); await drawn(); await wait(200); const tapped = await names("note"); check("a tap puts nothing", tapped === had, `${had.length} ${tapped.length} ${tapped.split("|").find((n, i) => n !== had.split("|")[i])}`); await key("degree-3"); await drawn(); await wait(200);
      const one = await count("note"); check("a degree puts a note where the tap was", (await names("note")) !== had);
      await wait(600); b = await bar(3); check("then a staff space is big enough to aim at", b.h / 4 >= 7.5, String(b.h / 4)); const pane = await rect("[data-engraved-scroll]"), before = await bar(2); check("the bar written and the one before it are whole in view", before.x >= pane.x - 1 && b.x + b.w <= pane.x + pane.w + 1, JSON.stringify([pane, before, b])); check("and the bar is still clear of the keys", b.y > 0 && b.y + b.h < foot.y && b.x > -2 && b.x < width, JSON.stringify(b));
      const seen = await hold(b.x + b.w * 0.6, b.y + b.h / 2, 0, -36, async () => { await shot("6-loupe"); return ev(`document.querySelector('[data-touch="loupe"]')?.dataset.note ?? ""`); });
      check("held, the loupe names the note", /^[A-G]/.test(seen), seen); check("and it's put", (await count("note")) > one, String(await count("note")));
      await wait(200); await shot("7-put"); check("the loupe is gone", !(await rect('[data-touch="loupe"]')));
      let n = await names("note"); const tallness = (await rect('[data-touch-bar="Write"]')).h; await key("rest"); await key("piano"); await wait(300);
      check("the piano is there", !!(await rect('[data-touch-bar="piano"]')));
      if (name === "phone") check("the piano stands in the keys' place", Math.abs((await rect('[data-touch-bar="Write"]')).h - tallness) < 1);
      const k = await ev(`(() => { const p = document.querySelector('[data-touch-bar="piano"]').getBoundingClientRect(); return [...document.querySelectorAll("[data-key]")].filter((e) => { const r = e.getBoundingClientRect(); return r.x > p.x + 60 && r.right < p.right - 60 && r.height > 80; }).slice(0, 3).map((e) => e.dataset.key); })()`);
      const press = async (m) => { const r = await rect(`[data-key="${m}"]`); await tap(r.cx, r.y + r.h - 16); await drawn(); };
      await press(k[0]); await press(k[1]); await wait(200); check("piano keys put notes", (await names("note")) !== n); n = await count("note");
      await key("joins"); await press(k[2]); await wait(200); check("and join a chord", (await count("note")) > n, `${n} ${await count("note")}`); await shot("8-piano");
      await key("piano"); await wait(150);
      await key("open-3:2"); await shot("9-tuplets"); await key("note.triplet"); check("the triplet is lit", await lit("note.triplet"));
    });
    await step("notes carried", async () => {
      await key("pane-Select"); await until(`document.querySelector('[data-touch-bar="Select"]')`); await wait(500); await drawn();
      check("the page goes back after note input", !(await ev(`/scale/.test(document.querySelector("[data-engraved-press]").parentElement.style.transform)`)));
      const places = () => ev(`JSON.stringify([...document.querySelectorAll('[data-anchor][data-kind="note"]')].map((e) => [e.dataset.anchor, e.dataset.bar, e.dataset.beat]))`);
      const note = await rect('[data-anchor][data-kind="note"][data-bar="3"]'), was = await places(), b = await bar(3); await tap(note.cx, note.cy);
      const seen = await hold(note.cx, note.cy, b.x + b.w * 0.8 - note.cx, 0, async () => { await shot("12-note-carried"); return ev(`document.querySelector('[data-touch="loupe"]')?.dataset.note ?? ""`); });
      check("a note carried says where it goes", /\d+\.\d\.\d\d/.test(seen), seen); check("and goes there", (await places()) !== was, was.slice(0, 200));
      await on('[data-touch-key="open-(×)"]'); await wait(200); await shot("13-ornaments");
      const thin = await ev(`[...document.querySelectorAll("[data-touch-key]")].filter((e) => { const r = e.getBoundingClientRect(), face = e.firstElementChild; return r.width < 43.9 || r.height < 44 || face.scrollWidth > face.clientWidth; }).map((e) => e.dataset.touchKey)`);
      check("ornaments: every key is 44 px and holds its word", !thin.length, JSON.stringify(thin));
      await key("note.ghost"); await drawn(); await wait(200); check("a ghost note is lit", await lit("note.ghost")); await key("choices-back");
      await on('[data-touch-key="open-Bar"]'); await wait(200); await key("mark.feel.swing"); await drawn(); await wait(200); await shot("13b-bar");
      const tight = await ev(`[...document.querySelectorAll("[data-touch-key]")].filter((e) => { const r = e.getBoundingClientRect(), face = e.firstElementChild; return r.width < 43.9 || r.height < 44 || face.scrollWidth > face.clientWidth; }).map((e) => e.dataset.touchKey)`);
      check("a bar's marks: every key is 44 px and holds its word", !tight.length, JSON.stringify(tight));
      check("swing from the bar on is lit", await lit("mark.feel.swing"));
      const texts = await names("text"); check("and printed over it", /Text, bar 3(\||$)/.test(texts), texts);
      await key("mark.feel.swing"); await drawn(); await wait(200); check("and off again", !(await lit("mark.feel.swing"))); await key("choices-back");
      await key("more"); await wait(200); await shot("14-more"); const menu = await rect("[data-chart-menu]"), foot = await rect("[data-touch-bar]");
      const rows = await ev(`[...document.querySelectorAll("[data-menu-row]")].map((e) => e.getBoundingClientRect().height)`);
      check("More opens what fits the note, over the keys", menu && rows.length > 5 && rows.every((h) => h >= 44) && menu.y >= 0 && menu.y + menu.h <= foot.y + 1, JSON.stringify([menu, foot, rows]));
      await ev(`document.querySelector('[data-menu-row="notes.voice-2"]')?.scrollIntoView({ block: "center" })`); await on('[data-menu-row="notes.voice-2"]'); await drawn(); await wait(200);
      check("a row does it and closes", !(await rect("[data-chart-menu]")) && /voice 2/.test(await ev("document.body.innerText")));
    });
    await step("marks and bars", async () => {
      const b = await bar(17), dyn = await rect('[data-anchor][data-kind="dynamic"][data-bar="17"]');
      check("there is a dynamic", !!dyn && !!b); await ev(`document.querySelector('[data-anchor][data-kind="dynamic"][data-bar="17"]').scrollIntoView({ block: "center" })`); await wait(300);
      const d = await rect('[data-anchor][data-kind="dynamic"][data-bar="17"]'); await tap(d.cx, d.y + d.h + 6); await wait(200); await shot("17-mark");
      check("a tap by a dynamic selects it", await until("/on beat 1 of bar 17/.test(document.body.innerText)", 5000)); check("it can be changed", !!(await rect('[data-touch-key="mark-change"]')));
      await key("mark-change"); await wait(400); await ev(`document.querySelector("[data-touch-typing] input").select()`); await page("Input.insertText", { text: "p" }); await wait(100); await key("typing-write"); await drawn(); await wait(300);
      const p = await rect('[data-anchor][data-kind="dynamic"][data-bar="17"]'), left = await count("dynamic"); await tap(p.cx, p.cy); await wait(200);
      check("typed again", await until("/\\bp on beat 1 of bar 17/.test(document.body.innerText)", 5000)); await key("erase"); await drawn(); await wait(300);
      check("and taken off, its bar left", (await count("dynamic")) < left && !!(await bar(17)), `${left} ${await count("dynamic")}`);
      const bars = await count("bar"), c = await bar(18); await tap(c.x + c.w * 0.7, c.cy); await wait(200); await key("bars.copy"); await key("more"); await wait(200); await shot("18-more-bar");
      await ev(`document.querySelector('[data-menu-row="bars.paste-new"]')?.scrollIntoView({ block: "center" })`); await on('[data-menu-row="bars.paste-new"]'); await drawn(); await wait(300);
      check("a bar is put in", (await count("bar")) === bars + 1, `${bars} ${await count("bar")}`); await key("notes.cut"); await drawn(); await wait(300); check("and cut again", (await count("bar")) === bars, `${bars} ${await count("bar")}`);
      await key("more"); await wait(200); await ev(`document.querySelector('[data-menu-row="chart.go-to"]')?.scrollIntoView({ block: "center" })`); await on('[data-menu-row="chart.go-to"]'); await wait(300); await shot("19-go-to");
      check("the field to go to a bar has the keyboard", await ev(`document.activeElement?.matches("[data-go-to-field]") ?? false`)); await page("Input.insertText", { text: "zz" }); await wait(150); await on("[data-go-to-go]"); await wait(200); await shot("19-go-to-missed");
      check("no such bar is said", /zz/.test(await ev(`document.querySelector("[data-go-to-missed]")?.innerText ?? ""`))); await ev(`document.querySelector("[data-go-to-field]").select()`); await page("Input.insertText", { text: "3" }); await wait(150); await on("[data-go-to-go]"); await wait(700);
      const three = await bar(3), foot = await rect("[data-touch-bar]"); check("and bar 3 is there to see", !!foot && three.y >= 0 && three.y + three.h <= foot.y, JSON.stringify([three, foot]));
      await key("more"); await wait(200); await ev(`document.querySelector('[data-menu-row="chart.transpose-to"]')?.scrollIntoView({ block: "center" })`); await on('[data-menu-row="chart.transpose-to"]'); await wait(300); await shot("20-transpose");
      const sheet = await rect("[data-transpose-to] [role=dialog]"); check("the keys to transpose to are on the page", !!sheet && sheet.x >= 0 && sheet.x + sheet.w <= width && sheet.y + sheet.h <= height, JSON.stringify(sheet)); await tap(width / 2, height - 6); await wait(200); check("and go away", !(await rect("[data-transpose-to]")));
      const at3 = await bar(3); await tap(at3.x + at3.w * 0.9, at3.cy); await wait(200); await key("more"); await wait(200); const beside = !!(await rect('[data-panel="palette"]')), row = await rect('[data-menu-row="panel.palette"]'); check("the menu has the palette, unless it's beside the chart", beside !== !!row);
      if (row) { await ev(`document.querySelector('[data-menu-row="panel.palette"]')?.scrollIntoView({ block: "center" })`); await on('[data-menu-row="panel.palette"]'); } else await tap(width / 2, 4); await wait(700); await shot("21-palette");
      const segno = '[data-palette="mark.sign.segno"]'; await ev(`document.querySelector('${segno}')?.scrollIntoView({ block: "center" })`); await wait(300); const cell = await rect(segno);
      check("every mark is there, a finger's size", !!cell && cell.w >= 44 && cell.h >= 44 && cell.y + cell.h <= height, JSON.stringify(cell)); await on(segno); await drawn(); await wait(300); check("and goes on the bar", await ev(`document.querySelector('${segno}')?.dataset.lit === "true"`));
      if (phone) await on('.as-pill [role=tab][aria-label="Palette"]'); else if (!beside) await on('[data-title-button="palette"]'); await wait(600); check("the keys are back", !!(await rect("[data-touch-bar]")));
      await key("undo"); await drawn(); await wait(300); check("Undo is under the thumb", !(await names("text")).split("|").includes("Text, bar 3"), await names("text"));
      const note = await rect('[data-anchor][data-kind="note"][data-bar="3"]'); await tap(note.cx, note.cy); await wait(200);
    });
    await step("the marks' keys", async () => {
      const were = (await rect("[data-touch-bar]")).h, box = "[data-touch-marks]"; await key("pane-Marks"); await until(`document.querySelector("${box}")`); await wait(400); await shot("23-marks");
      check("the marks take the keys' place", !name.startsWith("phone") || Math.abs((await rect("[data-touch-bar]")).h - were) < 1, `${were} ${(await rect("[data-touch-bar]")).h}`);
      const tight = await ev(`[...document.querySelectorAll("${box} [data-touch-key]")].filter((e) => { const r = e.getBoundingClientRect(), face = e.firstElementChild; return r.width < 43.9 || r.height < 44 || face.scrollWidth > face.clientWidth; }).map((e) => e.dataset.touchKey)`);
      check("every mark's key is 44 px and holds its word", !tight.length, JSON.stringify(tight));
      const b = await bar(3); await tap(b.x + b.w * 0.6, b.cy); await wait(300); const had = await count("dynamic"); await key("mark.dynamic.mf"); await drawn(); await wait(300);
      check("a mark goes on in one press, and is lit", (await count("dynamic")) > had && (await lit("mark.dynamic.mf")), `${had} ${await count("dynamic")}`); await key("undo"); await drawn(); await wait(200); check("and is undone", (await count("dynamic")) === had);
      const m = await rect(box); await touch("touchStart", [[m.x + m.w * 0.8, m.cy]]); for (let i = 1; i <= 10; i++) { await touch("touchMove", [[m.x + m.w * (0.8 - i * 0.06), m.cy]]); await wait(16); } await touch("touchEnd", []); await wait(900);
      const along = await ev(`document.querySelector("${box}").scrollLeft`); check("a swipe brings the next marks, a page of them", along > m.w * 0.5, String(along)); check("and puts none", (await count("dynamic")) === had); await shot("24-marks-more");
      await key("pane-Words"); await until('document.querySelector("[data-touch-typing] input")'); check("Words is one press, the keyboard's field open", await ev(`document.activeElement === document.querySelector("[data-touch-typing] input")`)); await shot("25-words"); if (!(await rect('[data-touch-key="typing-leave"]'))) await key("typing-more"); await key("typing-leave"); await wait(300);
      await key("pane-Select"); await wait(400); const note = await rect('[data-anchor][data-kind="note"][data-bar="3"]'); await tap(note.cx, note.cy); await wait(200);
    });
    if (name === "phone") await step("text", async () => {
      const glass = (tall) => ev(`Object.defineProperty(visualViewport, "height", { configurable: true, get: () => ${tall} }); visualViewport.dispatchEvent(new Event("resize"))`), focused = () => ev(`!!document.activeElement?.closest("[data-text-lines]")`), line = "[data-text-lines] .cm-line";
      // Turned to Text, its key is over the chart: the palette's is gone.
      for (let i = 0; i < 3 && !(await rect("[data-text-lines]")); i++) { await key("way"); await wait(400); } await glass(538); await wait(700);
      const box = await rect("[data-text-lines]"), tall = await ev(`Math.min(...[...document.querySelectorAll("${line}")].map((e) => e.getBoundingClientRect().height))`); check("text mode is four whole lines over the keyboard, and has it", box && Math.abs(box.h - 4 * tall) < 0.6 && Math.abs(box.y + box.h - 538) < 2 && await focused(), JSON.stringify([box, tall]));
      check("no palette, progress or transport", !(await rect("[data-touch-bar]")) && !(await rect('[data-phone="progress"]')) && !(await rect('[data-phone="transport-row"]')));
      // The caret in each section: its first bar is in sight; and it stays so within a word that doesn't read.
      const put = async (n) => { await ev(`document.querySelectorAll("${line}")[${n}].scrollIntoView({ block: "center" })`); await wait(100); const at = await ev(`(() => { const r = document.querySelectorAll("${line}")[${n}].getBoundingClientRect(); return [r.x + 30, r.y + r.height / 2]; })()`); await tap(...at); await wait(900); };
      const chart = () => ev(`(() => { const v = document.querySelector("[data-engraved-scroll]").getBoundingClientRect(); return [...document.querySelectorAll('[data-anchor][data-kind="section"]')].filter((e) => { const r = e.getBoundingClientRect(); return r.top >= v.top - 1 && r.bottom <= v.bottom; }).map((e) => e.dataset.section); })()`);
      const heads = await ev(`[...document.querySelectorAll("${line}")].map((e, i) => /^(IN|VS|CH|BR|INST) /.test(e.innerText.trim()) ? i : -1).filter((i) => i >= 0)`), missed = [];
      for (const [n, at] of heads.entries()) { await put(at); const seen = await chart(); if (!seen.length) missed.push([n, at, seen]); } check("the chart goes to the section the caret is in", heads.length > 1 && !missed.length, JSON.stringify([heads, missed]));
      const last = await scroll(); await put(heads[0]); check("another section's is another place", (await scroll())[1] !== last[1], String(last)); await put(heads.at(-1));
      const were = await scroll(); await page("Input.insertText", { text: "zz{" }); await wait(1200); check("a word that doesn't read yet leaves the chart where it is", Math.abs((await scroll())[1] - were[1]) < 30, `${were} ${await scroll()}`); await shot("26-text");
      for (let i = 0; i < 3; i++) for (const type of ["keyDown", "keyUp"]) await page("Input.dispatchKeyEvent", { type, key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8 }); await wait(900); check("the text keeps the keyboard", await focused());
      await glass(height); await wait(500); await on('[data-phone="edit"]'); await wait(500); check("the pencil goes back to the chart", !(await rect("[data-text-lines]")) && !!(await rect('[data-phone="transport-row"]')) && !!(await rect('[data-phone="progress"]')));
      await on('[data-phone="edit"]'); await wait(500); await key("pane-Select"); await wait(400); const note = await rect('[data-anchor][data-kind="note"][data-bar="3"]'); await tap(note.cx, note.cy); await wait(200); });
    await step("typing", async () => {
      await key("more"); await wait(200); await row("chord.type"); await wait(400);
      const field = "[data-touch-typing] input"; check("a chord typed has a field with the keyboard's focus", await ev(`document.activeElement === document.querySelector("${field}") && document.activeElement !== null`));
      await ev(`Object.defineProperty(visualViewport, "height", { configurable: true, get: () => ${Math.round(height * 0.6)} }); visualViewport.dispatchEvent(new Event("resize"))`); await wait(700); await shot("15-typing");
      const line = await rect("[data-touch-typing]"), b = await bar(3); check("the field is over the keyboard, the bar over the field", line && line.y + line.h <= Math.round(height * 0.6) && line.y + line.h > height * 0.6 - 30 && b.y > 0 && b.y + b.h < line.y, JSON.stringify([line, b]));
      const were = await names("chord"); await ev(`document.querySelector("${field}").select()`); await page("Input.insertText", { text: "4m7" }); await wait(200); await key("typing-write"); await drawn(); await wait(300);
      const now = await names("chord"); check("what's typed is written", now !== were && /4m7/.test(now), now.slice(0, 200)); check("and the keys are back", !!(await rect("[data-touch-bar]")) && !(await rect("[data-touch-typing]")));
      await key("more"); await wait(200); await row("chart.words"); await wait(400); await page("Input.insertText", { text: "Hold" }); await wait(100); await page("Input.insertText", { text: " " }); await wait(400);
      check("a syllable is written by a space, and the next one's field is empty", (await ev(`document.querySelector("${field}")?.value`)) === "", String(await ev(`document.querySelector("${field}")?.value`)));
      const at = () => ev(`document.querySelector("${field}")?.value ?? null`), kept = () => ev(`document.activeElement === document.querySelector("${field}")`);
      const slim = await ev(`[...document.querySelectorAll("[data-touch-typing] [data-touch-key]")].map((e) => { const r = e.getBoundingClientRect(); return [e.dataset.touchKey, r.width, r.height]; }).filter((k) => k[1] < 43.9 || k[2] < 44)`); check("the keys beside the field are 44 px", !slim.length, JSON.stringify(slim));
      await key("typing-back"); await wait(300); check("back, the word before is there", (await at()) === "Hold", String(await at())); check("and the field keeps the keyboard", await kept());
      await key("typing-on"); await wait(300); check("on, the next is empty again", (await at()) === "", String(await at()));
      await page("Input.insertText", { text: "me" }); await wait(100); await key("typing-hyphen"); await wait(300); if (name === "phone") { const one = await rect("[data-touch-typing]"); check("words are one row over the keyboard", one.h < 46, JSON.stringify(one)); await key("typing-more"); check("its other keys are a press away, the field still typed in", !!(await rect('[data-touch-key="typing-hold"]')) && !!(await rect('[data-touch-key="typing-verse-below"]')) && await kept()); await key("typing-more"); } check("a hyphen goes on to the next note", (await at()) === "" && await kept(), String(await at()));
      await key("typing-back"); await wait(300); check("and is written", (await at()) === "me-", String(await at())); await shot("16b-words-keys");
      await key("typing-write"); await drawn(); await wait(300); await shot("16-words");
      const c = await rect('[data-anchor][data-kind="chord"][data-bar="4"]'); await tap(c.cx, c.cy); await wait(200); await key("more"); await wait(200); await row("chord.frets"); await wait(400);
      check("a chord's fretboard shape has a field", (await ev(`document.querySelector("${field}")?.inputMode`)) === "numeric");
      if (await at() !== null) { await ev(`document.querySelector("${field}").select()`); await page("Input.insertText", { text: "32010" }); await wait(200); await shot("22-frets"); await key("typing-leave"); await wait(200); }
      await ev(`delete visualViewport.height; visualViewport.dispatchEvent(new Event("resize"))`); await wait(700); check("the keyboard gone, the window is whole", (await rect("[data-keyflow-window]")).h === height, String((await rect("[data-keyflow-window]")).h));
    });
    await step("pinch", async () => {
      const w0 = (await bar(3)).w, cy = height * 0.35;
      await touch("touchStart", [[width / 2 - 40, cy], [width / 2 + 40, cy]]); for (let i = 1; i <= 8; i++) { await touch("touchMove", [[width / 2 - 40 - i * 6, cy], [width / 2 + 40 + i * 6, cy]]); await wait(20); }
      await touch("touchEnd", []); await wait(300); const w1 = (await bar(3)).w; check("a pinch brings the page nearer", w1 > w0 * 1.5, `${w0} ${w1}`);
      if (phone) { await key("pane-Marks"); await wait(500); const w2 = (await bar(3)).w; check("and it is kept as other keys come up", Math.abs(w2 - w1) < 2, `${w1} ${w2}`); } await shot("10-near");
    });
    await key("done"); await wait(500); check("Done puts the bar away", !(await rect("[data-touch-bar]"))); await shot("11-done");
    // The keyboard up, an upright phone's window is wider than tall: it is upright still, and the field keeps the focus.
    if (name === "phone") await step("a field in Info", async () => {
      const typing = () => ev(`document.activeElement?.dataset.header ?? ""`), glass = (tall) => ev(`Object.defineProperty(visualViewport, "height", { configurable: true, get: () => ${tall} }); visualViewport.dispatchEvent(new Event("resize"))`);
      if (await rect('[data-phone="bars"]')) await on('[data-phone="bars"]'); await wait(400); await on('[aria-label="Info"]'); await until(`document.querySelector('[data-header="Title"]')`); await wait(500);
      await on('[data-header="Title"]'); check("a field pressed in Info has the keyboard", (await typing()) === "Title"); await glass(384); await wait(1200);
      const field = await rect('[data-header="Title"]'); check("the keyboard up, it keeps it and is in sight", (await typing()) === "Title" && field.y >= 0 && field.y + field.h <= 385, `${await typing()} ${JSON.stringify(field)}`); await shot("29-info");
      await glass(height); await wait(300);
    });
    check("no errors", !errors.length, errors.slice(0, 3).join(" | "));
  } catch (e) { check("ran to its end", false, String(e.stack).slice(0, 400)); } finally { await close(); }
};
await Promise.all([["phone", 402, 874], ["tablet", 820, 1180], ["phone-sideways", 874, 402], ["tablet-sideways", 1180, 820]].filter((s) => !only || s[0] === only).map(run));
console.log(bad ? `${bad} FAILED` : "ALL OK"); server.close(); process.exit(bad ? 1 : 0);
