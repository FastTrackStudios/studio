// Keyflow's web build in headless Chrome (docs/apps.md, "Web"): the bundle
// served at the root of its own origin, as keyflow.fasttrackstudio.app is
// (the app at `/editor`; `/`, its landing page, is tests/web/landing-check.mjs's), opened on the made-up charts at a phone's size (portrait
// and turned), a tablet's and a desktop's. What it holds it to:
//
//  - the console stays free of errors, and nothing is wider than the page;
//  - a phone (under 600 px wide, or turned: short and under 1000 wide) takes
//    the shell's phone form and starts on Home, the charts a list (title,
//    what it's in, key); a tap opens one;
//  - the shell's foot is its navigation: five tabs in a floating pill (Home,
//    Chart, Palette, Text, Info), each 40 px at least, in the window,
//    nothing on top of it, each opening what it says and the open one lit;
//    the round button beside it is New chart on Home; the top bar is back,
//    the title and Undo and Redo, and nothing in rows over the chart;
//  - a chart opens alone, in pages: one whole on the screen and the start of
//    the next, Session's progress bar over it and the transport under it, a
//    tap at an edge turning it and one in the middle showing and hiding the
//    rest, both clear of a notch and a home indicator;
//  - the chart is engraved for the width and fills the room between the bars,
//    more of it turned than before; under a sheet a tap on a beat selects it, a swipe
//    scrolls it and selects nothing;
//  - the palette, the Text and the Info open over the chart as a sheet with
//    the shell's handle (dragged between detents, or away), the chart
//    undimmed above it with its selected beat in sight; a palette press marks
//    the chart and Undo, by touch, takes it back; the input mode is in the
//    Palette's sheet, tempo, meter and key in Info's;
//  - the foot and the top bar clear a notch and a home indicator;
//  - a tablet's or a desktop's window has no foot, and its sidebars never take
//    more of it than the chart (600 to 1100 px); the desktop's stand as laid out;
//  - turned or resized, the arrangement follows at once.
//
// Playback (`plays`, on the made-up charts, no network): at a phone's size and
// a desktop's, nothing of the sound is fetched or started before the first
// Play; Play (the transport's under a phone's chart, the transport's on a
// desktop) opens it, says "The piano is loading" meanwhile, and then the
// engine's own meter hears the piano (real samples, from the AudioWorklet),
// its playhead moves and the transport shows it; Stop stops it and the meter
// goes quiet. The chart's count-in is clicked first.
// Keys of the piano are struck one by one and the pitch of what comes out of
// the page is measured, at 44100 and 48000 Hz (`keyflow-pitch.mjs`). The time from the press to the first sound is printed.
//
// Screenshots go to the shots folder.
//
// With DRIVE_NODE (a throwaway Drive node's URL, one song in its tree, and
// DRIVE_PUT, the command that puts a file there: tests/web/keyflow-drive.sh),
// a second pass over a signed-in account: Home lists its song without reading
// it, a chart is opened, edited and saved by itself, a new chart is made as a
// song, the page is reloaded and shows the edit, and a change made elsewhere is
// merged (or, when it overlaps, kept as a second song). A song with a recording
// beside it (KEYFLOW_SONGS, and tests/web/fixtures/keyflow-take.mp3 as TAKE_MP3, put in its
// folder) plays both: the recording is fetched from the node by a signed URL,
// decoded a piece at a time in a worker and heard (its own meter), with the piano; a song whose
// recording is missing plays the piano alone and says why. Without DRIVE_NODE
// that pass is skipped, and says so.
//
//   node tests/web/keyflow-check.mjs <public dir | http://…> [shots dir]

import { copyFile, mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { execFileSync } from "node:child_process";
import { request as httpRequest } from "node:http";
import { connect as tcpConnect } from "node:net";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { tmpdir } from "node:os";
import { browser, check, results, serve } from "./hub-check.mjs";
import { pitches } from "./keyflow-pitch.mjs";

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
const sized = (name) => sizes.find((size) => size.name === name);
// The shell's own phone form (app-shell's PHONE_BELOW) and a phone turned.
const isPhone = (w, h) => w < 600 || (h < 560 && w < 1000);
const TOUCH = 44;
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
  // What the foot and the top bar hold: every control, with its rectangle.
  const controls = () =>
    evaluate(`(() => {
      const named = (e) => e.getAttribute("aria-label") || e.dataset.phone || e.dataset.titleButton || e.dataset.tool || e.dataset.titleGroup || "?";
      const selector = "[role=tab], .as-round, [data-phone=back], [data-phone=undo], [data-phone=redo], [data-title-button], [data-tool], [data-title-group], [data-mix]";
      return [...document.querySelectorAll(selector)]
        .filter((e) => e.offsetParent !== null || getComputedStyle(e).position === "fixed")
        .map((e) => { const r = e.getBoundingClientRect(); return { name: named(e), x: r.x, y: r.y, w: r.width, h: r.height, right: r.right, bottom: r.bottom }; })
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
  // What's on top at the middle of `selector`: it, or inside it.
  const unobstructed = (selector) =>
    evaluate(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) return false; const r = e.getBoundingClientRect(); const top = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2); return !!top && (e === top || e.contains(top)); })()`);
  // The foot's tabs, as the shell draws them.
  const tabs = () =>
    evaluate(`[...document.querySelectorAll('.as-pill [role=tab]')].map((e) => { const r = e.getBoundingClientRect(); return { name: e.getAttribute("aria-label"), lit: e.getAttribute("aria-selected") === "true", x: r.x, y: r.y, w: r.width, h: r.height, right: r.right, bottom: r.bottom }; })`);
  const tab = (name) => `.as-pill [role=tab][aria-label="${name}"]`;
  const litTab = async () => (await tabs()).filter((t) => t.lit).map((t) => t.name).join(",");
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
  // A finger down on the sheet's handle, taken `by` px up (negative) or down, and lifted.
  const pull = async (by) => {
    const handle = await rect("[data-sheet-handle]");
    if (!handle) return false;
    const x = handle.x + handle.w / 2, y = handle.y + 8;
    // A finger stays on the screen.
    by = Math.min(by, (await evaluate("innerHeight")) - y - 4);
    await page("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
    for (let i = 1; i <= 10; i++) {
      await wait(16);
      await page("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y: y + (by * i) / 10 }] });
    }
    // Held still a moment before it lifts, as a thumb settling a sheet is (no fling is left to eat the next tap).
    await wait(200);
    await page("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await wait(500);
    return true;
  };
  const said = () => evaluate(`document.querySelector("[data-phone-said]")?.innerText ?? ""`);
  const chords = () => evaluate(`[...document.querySelectorAll('[data-anchor][data-kind="chord"], [data-anchor][data-kind="dynamic"]')].map((e) => e.getAttribute("aria-label")).join("|")`);
  // A chart as a phone opens it: alone, in pages, its progress over it and the transport under it.
  const pagesTurn = async () => {
    const alone = () => evaluate(`document.querySelector("[data-keyflow-window]")?.dataset.chartOnly === "true"`);
    const pageTops = () => evaluate(`[...document.querySelectorAll("[data-page]")].map((e) => { const r = e.getBoundingClientRect(); return { y: r.y, bottom: r.bottom }; })`);
    // The pages once `there` holds of them, or as they are after fifteen seconds: a turn is animated, and a busy machine draws few frames (two seconds at a load of 170).
    const pagesOnce = async (there) => {
      let tops = await pageTops();
      for (const end = Date.now() + 15000; !there(tops) && Date.now() < end; tops = await pageTops()) await wait(100);
      return tops;
    };
    const words = () => evaluate(`document.querySelector("[data-phone=practising]")?.innerText.replace(/\\s+/g, " ").trim() ?? ""`);
    const { innerWidth: iw, innerHeight: ih } = await evaluate("({ innerWidth, innerHeight })");
    check(at("a chart opens alone: no bar and no foot of the window's"), (await alone()) && !(await present(".as-topbar")) && !(await present(".as-pill")));
    const progress = await rect("[data-progress-song]");
    const sections = await evaluate(`document.querySelectorAll("[data-progress-section]").length`);
    check(at("Session's progress bar is over it, with the song's sections"), !!progress && progress.y >= 0 && progress.w >= iw * 0.9 && sections >= 3, JSON.stringify({ progress, sections }));
    const buttons = await evaluate(`[...document.querySelectorAll("[data-phone=transport-row] [role=button]")].map((e) => { const r = e.getBoundingClientRect(); return { name: e.dataset.phone, w: r.width, h: r.height, right: r.right, bottom: r.bottom }; })`);
    const upright = ih > iw, topped = await evaluate(`[...document.querySelectorAll("[data-phone=chart-top] [role=button]")].map((e) => e.dataset.phone).join(",")`);
    check(at("over it back, where it is and the pencil; on its side they're in the transport"), topped === (upright ? "back,practising,edit" : ""), topped);
    check(at("the transport is under it: previous, Play, next, the pen, and everything"), buttons.map((b) => b.name).join(",") === (upright ? "previous,play,next,pen,bars" : "practising,previous,play,next,edit,pen,bars") && buttons.every((b) => b.w >= TOUCH - 0.5 && b.h >= TOUCH - 0.5 && b.right <= iw && b.bottom <= ih), JSON.stringify(buttons));
    const { view } = await chartAt();
    const tops = await pageTops();
    check(at("a page is whole on the screen, with the start of the next under it"), tops.length >= 2 && tops[0].y >= view.y - 1 && tops[0].bottom < view.bottom && tops[1].y < view.bottom - 20 && tops[1].bottom > view.bottom, JSON.stringify({ view, tops: tops.slice(0, 3) }));
    await shot("alone");
    const centre = { x: view.x + view.w / 2, y: view.y + view.h / 2 };
    // What the page is told and does of the tap, said when it doesn't turn.
    await evaluate(`(() => {
      const log = (window.__tapped = []), from = performance.now();
      const say = (...what) => log.push([Math.round(performance.now() - from), ...what].join(" "));
      for (const name of ["touchstart", "touchend", "touchcancel", "contextmenu", "click"]) addEventListener(name, (e) => say(name, e.target.dataset?.engravedPress === undefined ? e.target.tagName : "chart"), true);
      const scroll = Element.prototype.scroll;
      Element.prototype.scroll = function (...to) { say("scroll", JSON.stringify(to[0]), "from", Math.round(this.scrollTop)); return scroll.apply(this, to); };
      addEventListener("scroll", (e) => say("at", Math.round(e.target.scrollTop ?? 0)), true);
    })()`);
    await tap({ x: iw - 16, y: centre.y });
    const turned = (now) => Math.abs(now[1].y - tops[0].y) <= 3;
    const next = await pagesOnce(turned);
    check(at("a tap at the right edge turns to the next page"), turned(next) && (await alone()), turned(next) ? "" : `${JSON.stringify(next.slice(0, 2))} after ${(await evaluate("window.__tapped")).slice(0, 20).join(", ")}`);
    await shot("alone-next");
    await tap({ x: 16, y: centre.y });
    const back = (now) => Math.abs(now[0].y - tops[0].y) <= 3;
    const returned = await pagesOnce(back);
    check(at("and at the left edge back"), back(returned), JSON.stringify(returned.slice(0, 2)));
    const start = await words();
    await tapOn("[data-phone=next]");
    await wait(700);
    const stepped = await words();
    check(at("Next section moves on, and says where"), stepped !== start && /\d+\.\d+\.\d\d/.test(stepped), `${start} → ${stepped}`);
    await tapOn(`[data-progress-section="${sections - 1}"]`);
    await wait(700);
    const last = await pagesOnce((now) => now[0].bottom < view.y);
    check(at("a section tapped in the progress bar goes there, its page shown"), (await words()) !== stepped && last[0].bottom < view.y, `${stepped} → ${await words()}`);
    await shot("alone-section");
    for (let i = 0; i < sections + 1; i++) await tapOn("[data-phone=previous]");
    await wait(700);
    const home = await pageTops();
    await tap(centre);
    check(at("a tap in the middle shows everything"), !(await alone()) && (await present(".as-topbar")) && (await present(".as-pill")) && (await present("[data-phone=progress]")) === upright);
    check(at("and the music stays where it was"), Math.abs((await pageTops())[0].y - home[0].y) <= 3 && (await pageTops()).length === home.length, `${home[0].y} → ${(await pageTops())[0].y}`);
    const full = (await chartAt()).view;
    await tap({ x: full.x + full.w / 2, y: full.y + full.h / 2 });
    check(at("and another hides it"), await alone());
    await tapOn("[data-phone=bars]");
    check(at("the last button shows everything too"), !(await alone()) && (await present(".as-pill")));
    await wait(300);
  };
  const windowState = () => evaluate(`document.querySelector("[data-keyflow-window]")?.dataset.keyflowWindow ?? ""`);

  try {
    if (size.mobile) await page("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await page("Emulation.setDeviceMetricsOverride", { width: size.width, height: size.height, deviceScaleFactor: size.scale, mobile: size.mobile });
    await page("Page.navigate", { url: `${origin}/editor?fixture` });
    check(at("the window opens"), await until(`document.querySelector("[data-keyflow-window]")`, 40000));
    const phone = isPhone(size.width, size.height);
    const iw = await evaluate("innerWidth"), ih = await evaluate("innerHeight");
    check(at("nothing is wider than the page"), await evaluate("document.documentElement.scrollWidth <= innerWidth"));

    if (phone) {
      check(at("it takes the phone arrangement and the shell's phone form"), await until(`document.querySelector('[data-arrangement="phone"]') && document.querySelector('.app-shell[data-form="phone"]')`, 5000));
      // Starts on Home: the charts, a clean list.
      check(at("it starts on Home"), (await windowState()) === "home" && (await present("[data-home]")));
      const rows = await evaluate(`[...document.querySelectorAll('[data-library-kind="chart"]')].map((e) => ({ name: e.dataset.libraryChart, text: e.innerText.replace(/\\s+/g, " ").trim() }))`);
      check(at("Home lists the charts: title, tempo, meter, bars and key each"), rows.length >= 3 && rows.every((r) => /BPM/.test(r.text) && /\d\/\d/.test(r.text) && /bars?/.test(r.text) && r.text.includes(r.name)), JSON.stringify(rows.slice(0, 2)));
      check(at("each has its key in a chip"), (await evaluate(`document.querySelectorAll('[data-library-kind="chart"] [data-key]').length`)) === rows.length);
      check(at("Home has no chart, no sheet and no rows of buttons over it"), !(await present("[data-engraved-page]")) && !(await present("[data-sheet]")) && !(await present("[data-phone=input]")));
      await shot("home");

      // The shell's foot: the tabs in the pill.
      const foot = await tabs();
      check(at("the foot's tabs are Home, Chart, Palette, Text, Info"), foot.map((t) => t.name).join(",") === "Home,Chart,Palette,Text,Info", foot.map((t) => t.name).join(","));
      const small = foot.filter((t) => t.w < TOUCH - 0.5 || t.h < TOUCH - 0.5).map((t) => `${t.name} ${Math.round(t.w)}x${Math.round(t.h)}`);
      check(at(`each tab is ${TOUCH} px at least`), foot.length === 5 && small.length === 0, small.join(", "));
      const out = foot.filter((t) => t.x < -1 || t.y < -1 || t.right > iw + 1 || t.bottom > ih + 1).map((t) => t.name);
      check(at("no tab is clipped by the window"), out.length === 0, out.join(", "));
      check(at("no tab overlaps another"), overlaps(foot).length === 0, overlaps(foot).join(", "));
      let covered = [];
      for (const t of foot) if (!(await unobstructed(tab(t.name)))) covered.push(t.name);
      check(at("nothing is on top of any tab"), covered.length === 0, covered.join(", "));
      check(at("Home is the one lit"), (await litTab()) === "Home", await litTab());
      const round = await rect('.as-round[aria-label="New chart"]');
      check(at("the round button is New chart on Home, 40 px at least, beside the pill"), !!round && round.w >= TOUCH && round.h >= TOUCH && round.x >= foot[4].right - 1, JSON.stringify(round));
      check(at("the round button is in the window and unobstructed"), !!round && round.right <= iw + 1 && round.bottom <= ih + 1 && (await unobstructed('.as-round[aria-label="New chart"]')));
      // The top bar: compact, with a title and nothing else on Home.
      const bar = await rect(".as-topbar");
      check(at("the top bar is compact: one row"), !!bar && bar.h <= 64, bar && `${Math.round(bar.h)}`);
      check(at("on Home it says Keyflow, with no back"), (await evaluate(`document.querySelector("[data-phone=title]")?.innerText`)) === "Keyflow" && !(await present("[data-phone=back]")));

      // A tap opens the chart.
      await tapOn("[data-library-chart]");
      check(at("a chart pressed opens"), await until(engraved, 20000) && (await windowState()) === "chart");
      await until(`document.querySelector("[data-anchor]")`);
      await wait(700);
      await pagesTurn();
      check(at("the Chart tab is lit"), (await litTab()) === "Chart", await litTab());
      const title = await evaluate(`document.querySelector("[data-phone=title]")?.innerText`);
      check(at("the top bar says the chart's title, with back, Undo and Redo"), !!title && title !== "Keyflow" && (await present("[data-phone=back]")) && (await present("[data-phone=undo]")) && (await present("[data-phone=redo]")), title);
      const topControls = (await controls()).filter((c) => /Back|Undo|Redo/i.test(c.name));
      const tiny = topControls.filter((c) => c.w < TOUCH - 0.5 || c.h < TOUCH - 0.5).map((c) => `${c.name} ${Math.round(c.w)}x${Math.round(c.h)}`);
      check(at(`the top bar's buttons are ${TOUCH} px at least`), topControls.length === 3 && tiny.length === 0, tiny.join(", "));
      check(at("no rows of buttons over the chart"), !(await present("[data-phone=input]")) && !(await present("[data-phone-bar]")) && !(await present('[data-slot="toolbar"]')));
      check(at("on a chart the round button is Play (the web plays, since playback)"), await present('.as-round[aria-label="Play"]'));
      await shot("chart");

      const { view } = await chartAt();
      const barsBottom = ((await rect("[data-phone=progress]")) ?? (await rect(".as-topbar")))?.bottom ?? 0;
      const footTop = Math.min(...(await tabs()).map((t) => t.y));
      const room = footTop - barsBottom;
      const seen = view ? Math.min(view.bottom, footTop) - Math.max(view.y, barsBottom) : 0;
      check(at("the chart fills the width"), !!view && view.w >= iw * 0.95, view && `${view.w} of ${iw}`);
      // The page itself, not only its view: a hairline of ground round it, and no empty strip over it.
      const paper = await evaluate(`(() => { const e = document.querySelector("[data-engraved-page] svg[data-page], [data-engraved-page] [data-anchor]")?.closest('[style*="margin"]'); if (!e) return null; const r = e.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width }; })()`);
      if (size.width < size.height) check(at("the page is as wide as the screen, right under its progress"), !!paper && paper.w >= iw * 0.96 && paper.x >= 0 && paper.y - barsBottom <= 12, JSON.stringify({ paper, barsBottom }));
      check(at("the chart is most of the room between the top bar and the foot"), seen >= room * 0.9, `${Math.round(seen)} of ${Math.round(room)}`);
      if (size.width > size.height) check(at("turned, the chart shows clearly more than before (180 px)"), seen >= 230, `${Math.round(seen)}`);
      else check(at("upright, the chart shows most of the screen"), seen >= ih * 0.6, `${Math.round(seen)} of ${ih}`);
      check(at("the chart is engraved for the width (no sideways reading)"), await evaluate(`(() => { const e = ${scroller}; return !e || e.scrollWidth <= e.clientWidth + 1; })()`));
      check(at("the chart is on top where it's shown"), await chartOnTop());

      // With a sheet open the chart is edited: a tap on a chord selects its beat; a swipe scrolls and selects nothing.
      await tapOn(tab("Palette"));
      await evaluate(`document.querySelector('[data-anchor][data-kind="chord"][data-bar="3"]')?.scrollIntoView({ block: "center" })`);
      await wait(300);
      const chord = await rect('[data-anchor][data-kind="chord"][data-bar="3"]');
      const before = await selectedStatus();
      if (chord) await tap(middle(chord));
      const status = await selectedStatus();
      check(at("a tap on a beat selects it"), !!chord && status !== before && /\b3\.\d\.\d\d/.test(status) && !!(await selectedMark()), status);
      const was = await scrolled();
      await swipe(-260);
      const now = await scrolled();
      check(at("a swipe scrolls the chart"), now > was, `${was} → ${now}`);
      check(at("and selects nothing, drags nothing"), (await selectedStatus()) === status, await selectedStatus());
      await swipe(260);
      if (chord) {
        await evaluate(`document.querySelector('[data-anchor][data-kind="chord"][data-bar="3"]')?.scrollIntoView({ block: "center" })`);
        await wait(300);
        const again = await rect('[data-anchor][data-kind="chord"][data-bar="3"]');
        if (again) await tap(middle(again));
      }
      await tapOn(tab("Chart"));

      // Each tab opens what it says; the open one is lit; the chart stays on top above the sheet.
      const sheets = { Palette: "palette", Text: "text", Info: "inspector" };
      for (const [name, part] of Object.entries(sheets)) {
        await tapOn(tab(name));
        const sheet = await rect(`[data-sheet="${part}"]`);
        check(at(`${name} opens as a sheet`), !!sheet);
        if (!sheet) continue;
        check(at(`${name}: its tab is the one lit`), (await litTab()) === name, await litTab());
        const footNow = (await rect(".as-foot"))?.y ?? ih;
        check(at(`${name}: the sheet stands on the foot, the foot stays in sight`), Math.abs(sheet.bottom - footNow) <= 2 && footNow < ih - 40, `sheet ends ${Math.round(sheet.bottom)}, foot at ${Math.round(footNow)}`);
        check(at(`${name}: the sheet has the shell's handle, named`), (await present("[data-sheet-handle]")) && /\S/.test(await evaluate(`document.querySelector("[data-sheet-handle]").getAttribute("aria-label")`)));
        check(at(`${name}: one sheet at a time`), (await evaluate(`document.querySelectorAll("[data-sheet]").length`)) === 1);
        const room = await chartAt();
        check(at(`${name}: the chart keeps room above it`), !!room.view && room.view.bottom <= sheet.y + 1 && room.view.h >= 100, room.view && `${Math.round(room.view.h)}`);
        const mark = await selectedMark();
        check(at(`${name}: the selected beat is in sight above it`), !!mark && !!room.view && mark.y >= room.view.y - 1 && mark.bottom <= sheet.y + 1, mark && `at ${Math.round(mark.y)}–${Math.round(mark.bottom)}, sheet at ${Math.round(sheet.y)}`);
        check(at(`${name}: the chart is undimmed and on top above it`), (await chartOnTop()) && !(await evaluate(`!!document.querySelector('.as-sheet-layer')`)));
        if (name === "Palette") {
          const modes = await rect('[data-phone="input-modes"]');
          check(at("Palette: the way of writing (Write, Text: one key that turns) is in its sheet"), !!modes && modes.y >= sheet.y - 1 && modes.bottom <= sheet.bottom + 1 && (await evaluate(`document.querySelectorAll('[data-phone="input-modes"] [data-tool="way"]').length`)) === 1);
          const inputs = await evaluate(`[...document.querySelectorAll('[data-phone="input-modes"] [data-tool="way"]')].map((e) => { const r = e.getBoundingClientRect(); return { w: r.width, h: r.height }; })`);
          check(at(`Palette: that key is ${TOUCH} px at least`), inputs.length === 1 && inputs.every((r) => r.w >= TOUCH - 0.5 && r.h >= TOUCH - 0.5), JSON.stringify(inputs));
        }
        if (name === "Info") {
          check(at("Info: tempo, meter and key are in it"), (await present('[data-song="tempo"]')) && (await present('[data-song="meter"]')) && (await present('[data-song="key"]')));
        }
        await shot(`sheet-${name.toLowerCase()}`);
      }

      // The sheet's handle: pulled up it is large, down and away it closes.
      await tapOn(tab("Palette"));
      const medium = await rect('[data-sheet="palette"]');
      check(at("the sheet opens at its medium detent"), (await evaluate(`document.querySelector("[data-sheet]")?.dataset.detent`)) === "medium" && !!medium);
      await pull(-200);
      const large = await rect('[data-sheet="palette"]');
      check(at("pulled up by its handle, it is large"), (await evaluate(`document.querySelector("[data-sheet]")?.dataset.detent`)) === "large" && !!large && large.h > medium.h + 40, large && `${Math.round(medium.h)} → ${Math.round(large.h)}`);
      await shot("sheet-large");
      await pull(Math.min(ih, 700));
      check(at("pushed down by its handle, it goes away"), !(await present("[data-sheet]")), "");
      check(at("and its tab is no longer lit: Chart is"), (await litTab()) === "Chart", await litTab());

      // Palette again, then the same tab closes it; the Chart tab closes any.
      await tapOn(tab("Palette"));
      await tapOn(tab("Palette"));
      check(at("the open sheet's tab pressed again returns to the bare chart"), !(await present("[data-sheet]")) && (await litTab()) === "Chart", `${await present("[data-sheet]")} ${await litTab()}`);
      await tapOn(tab("Text"));
      await tapOn(tab("Chart"));
      check(at("Chart returns to the bare chart"), !(await present("[data-sheet]")) && (await litTab()) === "Chart");

      // A palette press shows its result above the sheet; Undo, by touch, takes it back.
      // Bar 30 is of the second verse, which is written as the first: it has no text to change.
      await tapOn(tab("Palette"));
      await evaluate(`document.querySelector('[data-anchor][data-kind="bar"][data-bar="30"]')?.scrollIntoView({ block: "center" })`);
      await wait(300);
      await tapOn('[data-anchor][data-kind="bar"][data-bar="30"]');
      await evaluate(`document.querySelector('[data-palette="chord.degree-5"]')?.scrollIntoView({ block: "center" })`);
      await wait(200);
      await tapOn(`[data-palette="chord.degree-5"]`);
      // A busy machine draws it later (a quarter of a second at a thirtieth of the speed).
      await until(`document.querySelector("[data-phone-said]")?.innerText`, 5000);
      const why = await said();
      check(at("a refused press says why, above the sheet"), why.length > 0 && (await rect("[data-phone-said]"))?.bottom <= (await rect('[data-sheet="palette"]')).y + 1, why);
      await tapOn(tab("Chart"));
      let wrote = false, shownAbove = false, where = "", undone = false, restored = "", marked = "";
      const tried = [];
      for (const bar of [8, 12, 16, 11, 15, 20]) {
        await tapOn(tab("Palette"));
        await evaluate(`document.querySelector('[data-anchor][data-kind="bar"][data-bar="${bar}"]')?.scrollIntoView({ block: "center" })`);
        await wait(300);
        const target = await rect(`[data-anchor][data-kind="chord"][data-bar="${bar}"]`) ?? (await rect(`[data-anchor][data-kind="bar"][data-bar="${bar}"]`));
        if (!target) continue;
        await tap(middle(target));
        const had = await chords();
        // The sheet is scrolled to the cell, as a thumb would.
        await evaluate(`document.querySelector('[data-palette="mark.dynamic.ff"]')?.scrollIntoView({ block: "center" })`);
        await wait(200);
        const cell = await tapOn(`[data-palette="mark.dynamic.ff"]`);
        tried.push(`${bar}:${cell ? "" : "nocell "}${(await selectedStatus()).replace(/^.*· /, "")}${(await said()).slice(0, 30)}`);
        marked = await chords();
        if (marked !== had) {
          wrote = true;
          const pressed = await rect(`[data-sheet="palette"]`);
          const picked = await selectedMark();
          const above = (await chartAt()).view;
          shownAbove = !!picked && !!pressed && !!above && picked.bottom <= pressed.y + 1 && picked.y >= above.y - 1;
          where = `bar ${bar}: beat at ${picked && Math.round(picked.y)}–${picked && Math.round(picked.bottom)}, chart ${above && Math.round(above.y)}–${above && Math.round(above.bottom)}, sheet at ${pressed && Math.round(pressed.y)}`;
          await shot("palette-pressed");
          // Undo, by touch, with the sheet still up.
          await tapOn("[data-phone=undo]");
          restored = await chords();
          undone = restored === had;
          break;
        }
        await tapOn(tab("Chart"));
      }
      check(at("a palette press marks the chart, the beat in sight above the sheet"), wrote && shownAbove, wrote ? where : `no bar took the mark: ${tried.join("; ")}`);
      check(at("Undo, by touch, takes the press back"), undone, wrote ? `${(await said()).slice(0, 60)} | had/now differ: ${restored === marked ? "unchanged by undo" : "changed otherwise"}` : "no press to undo");
      if (wrote) {
        await tapOn("[data-phone=redo]");
        check(at("Redo, by touch, does it again"), (await chords()) === marked);
        await tapOn("[data-phone=undo]");
      }
      await tapOn(tab("Chart"));

      // Note input is in the Palette's sheet: pressing Note lights it.
      await tapOn(tab("Palette"));
      const way = '[data-phone="input-modes"] [data-tool="way"]';
      await tapOn(way);
      const litModes = await evaluate(`(() => { const e = document.querySelector('${way}'); return e.dataset.lit + " " + e.innerText.trim(); })()`);
      check(at("the way of writing pressed in the Palette's sheet is lit"), litModes === "true Write", litModes);
      // The keys take the tabs' place: out of them again, by the keys' own Done, and the foot back.
      await tapOn(tab("Chart")); await tapOn('[data-touch-key="pane-Select"]');
      if (await until(`document.querySelector('[data-touch-key="done"]')`, 3000)) await tapOn('[data-touch-key="done"]');
      if (await until(`document.querySelector("[data-phone=bars]")`, 3000)) await tapOn("[data-phone=bars]");
      check(at("done with the keys, the tabs are back"), await until(`document.querySelector('.as-pill [role=tab]')`, 3000));
      await tapOn(tab("Chart"));
      // A bar with text of its own selected, by finger, beside the Palette.
      await tapOn(tab("Palette"));
      await evaluate(`document.querySelector('[data-anchor][data-kind="bar"][data-bar="20"]')?.scrollIntoView({ block: "center" })`); await wait(300);
      await tapOn('[data-anchor][data-kind="bar"][data-bar="20"]');

      // The Text sheet and a keyboard: a window made shorter keeps the caret's line in view.
      await tapOn(tab("Text"));
      const editor = await rect('[data-panel="text"]');
      check(at("the Text sheet holds the editor"), !!editor && editor.h > 60, editor && `${Math.round(editor.h)}`);
      // The sheet comes up, then the text is scrolled in it: over a second at a thirtieth of the speed.
      const inPane = `(() => { const p = document.querySelector(".kf-code-editor-pane"), m = p?.querySelector(".kf-chart-picked"); if (!m) return null; const a = p.getBoundingClientRect(), b = m.getBoundingClientRect(); return { overflow: getComputedStyle(p).overflowY, pane: [a.top, a.bottom], picked: [b.top, b.bottom] }; })()`;
      await until(`((p) => p && p.picked[0] >= p.pane[0] && p.picked[1] <= p.pane[1])(${inPane})`, 5000);
      const pane = await evaluate(inPane);
      check(at("the text scrolls, and the chord selected on the page is in view in it"), pane?.overflow === "auto" && pane.picked[0] >= pane.pane[0] && pane.picked[1] <= pane.pane[1], JSON.stringify(pane));
      const caret = (await rect('[data-panel="text"] [contenteditable]')) ?? (await rect('[data-panel="text"] textarea'));
      if (caret) {
        // In what is seen of it: the text is scrolled.
        const view = await rect(".kf-code-editor-pane"); await tap({ x: view.x + 40, y: view.y + Math.min(view.h - 10, 120) });
        await page("Input.dispatchKeyEvent", { type: "keyDown", key: "End", code: "End", windowsVirtualKeyCode: 35 });
        await page("Input.dispatchKeyEvent", { type: "keyUp", key: "End", code: "End", windowsVirtualKeyCode: 35 });
        const tall = size.height > size.width ? 520 : 300;
        await resize(size.width, tall);
        const line = await evaluate(`(() => { const s = getSelection(); if (!s || !s.rangeCount) return null; const at = s.getRangeAt(0).startContainer, e = at.nodeType === 1 ? at : at.parentElement; const r = s.getRangeAt(0).getClientRects()[0] ?? (e?.closest(".cm-line") ?? e)?.getBoundingClientRect(); return r ? { y: r.y, bottom: r.bottom } : null; })()`);
        const shorter = await rect('[data-sheet="text"]');
        const footShort = Math.min(...(await tabs()).map((t) => t.y));
        check(at("with a keyboard's height gone, the sheet fits what's left"), !!shorter && shorter.bottom <= tall + 1 && shorter.y >= 0 && shorter.bottom <= footShort + 2, !shorter ? await evaluate(`document.body.innerText.slice(0, 200)`) : `${Math.round(shorter.y)}–${Math.round(shorter.bottom)} of ${tall}`);
        check(at("and the caret's line is in view"), !line || (line.y >= 0 && line.bottom <= tall), JSON.stringify(line));
        await shot("keyboard");
        await resize(size.width, size.height);
      }
      await tapOn(tab("Chart"));

      // Back to Home by the top bar's back, and by the Home tab; the chart still there after.
      await tapOn("[data-phone=back]");
      check(at("the top bar's back goes to Home"), (await until(`document.querySelector("[data-home]")`, 5000)) && (await litTab()) === "Home");
      await tapOn(tab("Chart"));
      check(at("the Chart tab returns to the chart"), (await windowState()) === "chart" && (await present("[data-engraved-page]")));
      await tapOn(tab("Home"));
      check(at("the Home tab goes to Home"), (await windowState()) === "home");
      await tapOn(tab("Palette"));
      check(at("a panel's tab pressed on Home opens it over the chart"), (await windowState()) === "chart" && (await present('[data-sheet="palette"]')) && (await litTab()) === "Palette");
      await tapOn(tab("Home"));
      check(at("Home closes the sheet"), !(await present("[data-sheet]")) && (await windowState()) === "home");

      // New chart, the round button: an empty chart at once, nothing asked, and not kept until something is in it.
      const charts = await evaluate(`document.querySelectorAll('[data-library-kind="chart"]').length`);
      await tapOn('.as-round[aria-label="New chart"]');
      check(at("New chart opens an empty chart at once"), await until(`document.querySelector("[data-untitled]") && document.querySelectorAll('[data-anchor][data-kind="bar"]').length === 4`), `${await windowState()} ${await said()}`);
      check(at("nothing is asked first"), (await windowState()) === "chart" && !(await present("[data-name-chart]")));
      await shot("new-chart");
      // It opens ready for its chords, and its title is pressed there: read, not edited, a tap changes nothing.
      await until(`document.querySelector('[data-opening="title"]')`);
      // Pressed when the page has come to rest: it draws near for the chords.
      for (let was = "", i = 0; i < 20; i++) {
        const now = JSON.stringify(await rect('[data-opening="title"]'));
        if (now === was) break;
        was = now;
        await wait(120);
      }
      await tapOn('[data-opening="title"]');
      check(at("its title pressed is Chart setup, the field ready to type in"), await until(`document.querySelector("[data-name-input]") && document.activeElement === document.querySelector("[data-name-input]")`));
      await shot("chart-setup");
      await tapOn("[data-name-cancel]");
      check(at("Cancel leaves the chart as it was"), (await until(`!document.querySelector("[data-name-chart]")`)) && (await present("[data-untitled]")));
      // Done with them, then the foot back.
      if (await until(`document.querySelector('[data-touch-key="done"]')`, 3000)) await tapOn('[data-touch-key="done"]');
      if (await until(`document.querySelector("[data-phone=bars]")`, 3000)) await tapOn("[data-phone=bars]");
      await tapOn(tab("Home"));
      check(at("an empty new chart isn't in the list"), (await until(`document.querySelector("[data-home]")`)) && (await evaluate(`document.querySelectorAll('[data-library-kind="chart"]').length`)) === charts);
      await tapOn(tab("Home"));

      // Safe areas: a notch and a home indicator are cleared by the foot and the top bar.
      if (size.width < size.height) {
        let insetOk = true;
        try {
          await page("Emulation.setSafeAreaInsetsOverride", { insets: { top: 47, bottom: 34, left: 0, right: 0 } });
        } catch {
          insetOk = false;
        }
        if (insetOk) {
          await wait(500);
          const pill = await rect(".as-pill");
          const first = await rect(".as-topbar [data-phone=title]");
          check(at("the foot clears the home indicator (34 px)"), !!pill && pill.bottom <= ih - 30, pill && `pill ends ${Math.round(pill.bottom)} of ${ih}`);
          check(at("the top bar clears the notch (47 px)"), !!first && first.y >= 47 - 0.5, first && `title at ${Math.round(first.y)}`);
          await shot("safe-areas");
          // The chart alone clears them too.
          await tapOn("[data-library-chart]");
          await until(`document.querySelector('[data-chart-only="true"] [data-page="1"]')`);
          await wait(500);
          const over = await rect("[data-progress-song]");
          const under = await rect("[data-phone=play]");
          check(at("alone, its progress clears the notch and its transport the home indicator"), !!over && over.y >= 47 && !!under && under.bottom <= ih - 34, JSON.stringify({ over, under }));
          await shot("alone-safe-areas");
          await tapOn("[data-phone=bars]");
          await tapOn(tab("Home"));
          await page("Emulation.setSafeAreaInsetsOverride", { insets: { top: 0, bottom: 0, left: 0, right: 0 } });
        } else {
          check(at("safe areas: this Chrome can emulate them"), false, "Emulation.setSafeAreaInsetsOverride is not available");
        }
      }
    } else {
      check(at("a window this size is docked: no phone form, no foot"), await until(`document.querySelector('[data-arrangement="docked"]') && document.querySelector('.app-shell[data-form="desktop"]')`, 5000) && !(await present(".as-foot")) && !(await present(".as-pill")) && !(await present("[data-phone=title]")));
      check(at("a chart is engraved"), await until(engraved));
      await until(`document.querySelector("[data-anchor]")`);
      await wait(700);
      await shot("chart");
      check(at("it starts on the chart as it always did"), (await windowState()) === "chart");
      check(at("the chart is on top where it's shown"), await chartOnTop());
      const bars = await controls();
      const clipped = bars.filter((c) => c.x < -1 || c.y < -1 || c.right > iw + 1 || c.bottom > ih + 1).map((c) => c.name);
      check(at("no control is clipped by the window"), clipped.length === 0, clipped.join(", "));
      const { view } = await chartAt();
      const sidebars = await evaluate(`[...document.querySelectorAll('[data-slot="left"], [data-slot="right"]')].map((e) => e.getBoundingClientRect().width)`);
      const taken = sidebars.reduce((a, b) => a + b, 0);
      check(at("the chart has the largest share of the window"), !!view && view.w > iw / 2 && view.w > taken, `${Math.round(view?.w)} of ${iw}, sidebars ${sidebars.map(Math.round)}`);
      check(at("it is no sheet's and no phone's here"), !(await present("[data-sheet]")) && !(await present("[data-phone-bar]")));
      if (size.width >= 1300) {
        check(at("both sidebars stand as laid out"), (await evaluate(`document.querySelectorAll('[data-slot="left"], [data-slot="right"]').length`)) === 2);
        check(at("the desktop's control bar and toolbar stand"), (await present("[data-control-bar]")) && (await present('[data-slot="toolbar"]')));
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

    // Turned or resized: the arrangement follows the size, live.
    const flipped = size.name === "tablet" || size.name === "desktop" || size.name === "landscape" ? [390, 844] : [844, 390];
    await resize(...flipped);
    const phoneNow = isPhone(...flipped);
    // A chart made a phone's is alone, until it's tapped.
    if (phoneNow && (await windowState()) === "chart") {
      check(at("made a phone's, the chart is alone"), await until(`document.querySelector('[data-chart-only="true"] [data-progress-song]')`, 5000));
      await wait(500);
      await tapOn("[data-phone=bars]");
    }
    check(at(`resized to ${flipped.join("x")}, the arrangement follows`), await until(phoneNow ? `document.querySelector('[data-arrangement="phone"]') && document.querySelector(".as-pill")` : `document.querySelector('[data-arrangement="docked"]') && !document.querySelector(".as-pill")`, 5000));
    await wait(700);
    if (phoneNow) {
      const here = await windowState();
      if (here === "chart") {
        check(at(`resized to ${flipped.join("x")}, a chart is still engraved and on top`), (await until(engraved, 8000)) && (await chartOnTop()));
      } else {
        check(at(`resized to ${flipped.join("x")}, Home lists the charts`), await until(`document.querySelector("[data-library-chart]")`, 5000));
      }
      const foot = await tabs();
      check(at(`resized to ${flipped.join("x")}, the foot's tabs are all in the window`), foot.length === 5 && foot.every((t) => t.x >= -1 && t.right <= flipped[0] + 1 && t.bottom <= flipped[1] + 1 && t.w >= TOUCH - 0.5 && t.h >= TOUCH - 0.5), JSON.stringify(foot.map((t) => [t.name, Math.round(t.w), Math.round(t.h)])));
    } else {
      check(at(`resized to ${flipped.join("x")}, a chart is still engraved and on top`), (await until(engraved, 8000)) && (await chartOnTop()));
    }
    await shot(`resized-${flipped.join("x")}`);
    await resize(size.width, size.height);
    check(at("and back again"), await until(phone ? `document.querySelector('[data-arrangement="phone"]') && document.querySelector(".as-pill")` : `document.querySelector('[data-arrangement="docked"]') && !document.querySelector(".as-pill")`, 5000));
  } finally {
    await shot("last").catch(() => {});
    check(at("the console has no errors"), errors.length === 0, errors.slice(0, 5).join(" | "));
    await close();
  }
}


// ── Playback ───────────────────────────────────────────────────────────────

// What the engine has heard (its own meter, from the AudioWorklet), and where it is.
const engineState = (evaluate) =>
  evaluate(`(() => { const e = globalThis.keyflowEngine; if (!e) return null; return { levels: e.levels(), silent: e.silent(), position: e.position() }; })()`);

// The sound's file requests so far: nothing of it is fetched before the first Play.
const soundFetched = (evaluate) => evaluate(`performance.getEntriesByType("resource").filter((r) => /\\/engine\\/|studio-web-engine|signalpack/.test(r.name)).map((r) => new URL(r.name).pathname).join(",")`);

// Play pressed as a person does it at `size`, and what comes of it, `heard` named by the meter.
// A fault in the app, as a browser reports one: early on the page starts again
// by itself, once; the next one it says so, and its button starts it again.
async function stops(origin) {
  const { page, close } = await browser();
  const at = (what) => `a fault: ${what}`;
  const evaluate = async (expression) => (await page("Runtime.evaluate", { expression, returnByValue: true })).result.value;
  const until = async (expression, ms = 40000) => {
    for (const end = Date.now() + ms; Date.now() < end; await wait(50)) if (await evaluate(`!!(${expression})`)) return true;
    return false;
  };
  const opened = `document.querySelector("[data-keyflow-window]") && !window.__before`;
  // A module whose one function is `unreachable`, called where nothing catches it.
  const fault = `window.__before = true; WebAssembly.instantiate(new Uint8Array([0,97,115,109,1,0,0,0,1,4,1,96,0,0,3,2,1,0,7,5,1,1,97,0,0,10,5,1,3,0,0,11])).then(({ instance }) => setTimeout(() => instance.exports.a())); 1`;
  try {
    await page("Page.navigate", { url: `${origin}/editor` });
    check(at("the window opens"), await until(opened));
    await evaluate(fault);
    check(at("in its first seconds the page starts again by itself"), await until(opened));
    await evaluate(fault);
    const said = `document.querySelector("#keyflow-stopped button")`;
    check(at("the next one is said, with a button"), await until(said, 5000));
    await evaluate(`${said}?.click()`);
    check(at("and the button starts it again"), await until(opened));
    // The stack run out, as Safari and Chrome report it; and a panic, told by its own hook.
    for (const [what, how] of [["the stack run out", `const deep = () => deep() + 1; deep()`], ["a panic", `dispatchEvent(new Event("keyflow-panicked"))`]]) {
      await evaluate(`window.__before = true; sessionStorage.setItem("keyflow-started-again", "1"); setTimeout(() => { ${how} }); 1`);
      check(at(`${what} is said too`), await until(said, 5000));
      await evaluate(`${said}?.click()`);
      check(at(`${what}: the button starts it again`), await until(opened));
    }
  } finally {
    await close();
  }
}

// Run in the page: how loud it is before the song is played from its start, and then until the piano's first chord.
async function counted() {
  const engine = globalThis.keyflowEngine;
  const analyser = new AnalyserNode(engine.context, { fftSize: 2048 });
  engine.studio.node.connect(analyser);
  const sound = new Float32Array(analyser.fftSize);
  const loudest = async (ms, on) => {
    let most = 0;
    for (const end = performance.now() + ms; performance.now() < end && on(); await new Promise((next) => setTimeout(next, 15))) {
      analyser.getFloatTimeDomainData(sound);
      most = Math.max(most, ...sound.map(Math.abs));
    }
    return most;
  };
  const before = await loudest(200, () => true);
  engine.levels(true);
  engine.play(0);
  const click = await loudest(4000, () => engine.levels().piano < 0.001);
  engine.stop();
  engine.studio.node.disconnect(analyser);
  return { before, click };
}

async function plays(origin, size) {
  const { page, errors, close } = await browser();
  const at = (what) => `${size.name}: playback: ${what}`;
  const evaluate = async (expression) => (await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result.value;
  const until = async (expression, ms = 20000) => {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      if (await evaluate(`!!(${expression})`)) return true;
      await wait(50);
    }
    return false;
  };
  const shot = async (name) => {
    const { data } = await page("Page.captureScreenshot", { format: "png" });
    await writeFile(join(shots, `${size.name}-play-${name}.png`), Buffer.from(data, "base64"));
  };
  const press = async (selector) => {
    const r = await evaluate(`(() => { const r = document.querySelector(${JSON.stringify(selector)})?.getBoundingClientRect(); return r ? { x: r.x + r.width / 2, y: r.y + r.height / 2 } : null; })()`);
    if (!r) return false;
    if (size.mobile) {
      await page("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [r] });
      await wait(40);
      await page("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    } else {
      for (const type of ["mousePressed", "mouseReleased"]) await page("Input.dispatchMouseEvent", { type, ...r, button: "left", clickCount: 1 });
    }
    return true;
  };
  const phone = isPhone(size.width, size.height);
  try {
    await page("Emulation.setDeviceMetricsOverride", { width: size.width, height: size.height, deviceScaleFactor: size.scale, mobile: size.mobile });
    await page("Page.navigate", { url: `${origin}/editor?fixture` });
    check(at("the window opens"), await until(`document.querySelector("[data-keyflow-window]")`, 40000));
    if (phone) {
      await until(`document.querySelector("[data-library-chart]")`);
      await press("[data-library-chart]");
    }
    check(at("a chart is engraved"), await until(`document.querySelector("[data-anchor]")`, 20000));
    await wait(700);
    const playButton = phone ? '[data-phone="play"][aria-label="Play"]' : '[data-title-button="play"]';
    const stopButton = phone ? '[data-phone="play"][aria-label="Stop"]' : '[data-title-button="stop"]';
    check(at("Play is where the arrangement puts it"), await until(`document.querySelector(${JSON.stringify(playButton)})`, 5000));
    check(at("before the first Play nothing of the sound is fetched or started"), (await soundFetched(evaluate)) === "" && (await engineState(evaluate)) === null && (await evaluate(`!document.documentElement.dataset.keyflowSound`)));

    // The press.
    const started = Date.now();
    // A chord pressed on the page is heard only once the sound is open: it opens and fetches nothing.
    if (!phone) {
      check(at("a chord symbol is pressed before the first Play"), await press('[data-kind="chord"][data-bar="1"]'));
      await wait(500);
      check(at("a chord pressed before the first Play fetches nothing of the sound"), (await soundFetched(evaluate)) === "" && (await engineState(evaluate)) === null);
      // As it opened: a bar selected is where Play would start.
      await page("Page.navigate", { url: `${origin}/editor?fixture` });
      check(at("the chart is engraved again"), await until(`document.querySelector("[data-anchor]")`, 40000));
    }
    check(at("Play is pressed"), await press(playButton));
    let loading = false;
    let sounded = null;
    let ready = null;
    while (Date.now() - started < 25000) {
      if (await evaluate(`document.body.innerText.includes("The piano is loading")`)) loading = true;
      const now = await engineState(evaluate);
      if (now && ready === null && now.levels.pianoIs === "ready") ready = Date.now() - started;
      if (now && now.levels.piano > 0.001) {
        sounded = Date.now() - started;
        break;
      }
      await wait(50);
    }
    check(at("the page says the piano is loading while it does"), loading);
    check(at("the engine is up, in a running context"), (await engineState(evaluate))?.levels.state === "running");
    check(at("the piano is heard (the engine's meter, real samples)"), sounded !== null, sounded === null ? JSON.stringify(await engineState(evaluate)) : `${sounded} ms from the press (ready at ${ready} ms)`);
    console.log(`  ${size.name}: press to the piano ready ${ready} ms, to its first sound ${sounded} ms (the chart's first note is later than the press)`);
    check(at("what was fetched is the engine, its module and the piano, each once (the worklet file loads by addModule, out of the timeline)"), await evaluate(`(() => { const names = performance.getEntriesByType("resource").map((r) => new URL(r.name).pathname); return [/^\\/engine\\/keyflow-engine\\.js$/, /^\\/engine\\/sound\\.json$/, /^\\/assets\\/studio-web-engine\\.[0-9a-f]+\\.wasm$/, /^\\/assets\\/salamander-grand\\.[0-9a-f]+\\.signalpack$/].every((n) => names.filter((m) => n.test(m)).length === 1); })()`), await soundFetched(evaluate));
    // Decoding the piano holds the audio thread, which then catches up in a burst: a chart let go into it loses a second.
    const [seconds, since] = await evaluate(`[globalThis.keyflowEngine.report.seconds, performance.now() - globalThis.keyflowEngine.readyAt]`);
    check(at("the chart waited for the piano, and none of it was raced through"), seconds < since / 1000 + 0.05, `${seconds.toFixed(2)} s in, ${Math.round(since)} ms after the piano was ready`);
    check(at("the transport shows it playing"), phone ? await until(`document.querySelector(${JSON.stringify(stopButton)})`, 3000) : await until(`document.querySelector('[data-title-transport="playing"]')`, 3000));
    const first = (await engineState(evaluate))?.position;
    await wait(700);
    const second = (await engineState(evaluate))?.position;
    check(at("the playhead moves"), typeof first === "number" && typeof second === "number" && second > first + 0.3, `${first} -> ${second}`);
    check(at("nothing is said of why it is silent"), (await engineState(evaluate))?.silent === null, JSON.stringify((await engineState(evaluate))?.silent));
    await shot("playing");

    // Stop.
    check(at("Stop is pressed"), await press(stopButton));
    check(at("the engine's playhead is gone"), await until(`globalThis.keyflowEngine.position() === null`, 3000));
    check(at("the transport shows it stopped"), phone ? await until(`document.querySelector(${JSON.stringify(playButton)})`, 3000) : await until(`document.querySelector('[data-title-transport="stopped"]')`, 3000));
    const heard = (await engineState(evaluate))?.levels.reports;
    await wait(1200);
    // A meter that is still being read: it reports every few blocks, whether or not it plays.
    check(at("the engine's meter reports on, stopped"), ((await engineState(evaluate))?.levels.reports ?? 0) > heard);
    await shot("stopped");
    // Every made-up chart counts in: its click is heard before the chart's first chord. The
    // click is on no track, so no meter has it: what comes out of the engine is listened to.
    const clicked = await evaluate(`(${counted})()`);
    check(at("the count-in clicks before the piano's first chord"), clicked.before < 0.01 && clicked.click > 0.1, JSON.stringify(clicked));
    if (!phone) {
      await wait(2000);
      await evaluate(`globalThis.keyflowEngine.levels(true)`);
      check(at("a chord symbol is pressed, stopped"), await press('[data-kind="chord"][data-bar="1"]'));
      check(at("the chord pressed is heard, and nothing plays"), (await until(`globalThis.keyflowEngine.levels().piano > 0.01`, 3000)) && (await evaluate(`globalThis.keyflowEngine.position() === null`)), JSON.stringify((await engineState(evaluate))?.levels));
    }
    // The pitch of what comes out, at the rates a phone or a computer runs at.
    for (const rate of phone ? [48000] : [44100, 48000]) {
      const out = await evaluate(`(${pitches})({ rate: ${rate}, keys: [38, 48, 57, 59, 60, 61, 64, 67, 72] }).catch((why) => ({ why: String(why) }))`);
      check(at(`each key of the piano sounds its own pitch at ${rate} Hz`), out?.rate === rate && out.heard.every(({ off, loud }) => Math.abs(off ?? 9) <= 0.3 && loud > 0.001), JSON.stringify(out));
    }
    // Again: it plays on, with no second start.
    check(at("Play again plays at once, with the engine already open"), await press(playButton) && (await until(`globalThis.keyflowEngine.intent.started`, 1000)));
    // A phone call: the device takes the sound and doesn't give it back.
    await evaluate(`(() => { const { context } = globalThis.keyflowEngine; context.resume = () => Promise.resolve(); context.suspend(); })()`);
    check(at("the sound taken by the device stops the playing, and Play is back"), phone ? await until(`document.querySelector(${JSON.stringify(playButton)})`, 8000) : await until(`document.querySelector('[data-title-transport="stopped"]')`, 8000));
    check(at("and it says why"), await until(`document.body.innerText.includes("The sound was stopped by the device: press Play to go on")`, 2000));
    await evaluate(`delete globalThis.keyflowEngine.context.resume`);
    check(at("one press of Play goes on"), await press(playButton) && (await until(`globalThis.keyflowEngine.levels().state === "running" && globalThis.keyflowEngine.report.transport.playing`, 5000)));
    await press(stopButton);
  } finally {
    check(at("the console has no errors"), errors.length === 0, errors.slice(0, 5).join(" | "));
    await close();
  }
}

// ── The signed-in account, against a throwaway Drive node ──────────────────

const SPACE = "fixture";
const SONG = "Studio/Songs/Harbor Lights/Harbor Lights.session";
const nowait = (ms) => new Promise((ok) => setTimeout(ok, ms));

// The site as keyflow.fasttrackstudio.app serves it: `/editor` is the app, its
// config.json names Drive at /api, and /api (and its /sync socket) go to the node.
// `reads` collects the files the page asked the node for.
async function accountSite(root, node, { signedOut = false } = {}) {
  const reads = [];
  const toNode = (req, res, url) => {
    // Nobody signed in: Drive says so and offers its sign-in (never followed here).
    if (signedOut && url.pathname === "/api/orgs") {
      res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ signed_in: false, auth: { issuer: "http://127.0.0.1:9/issuer", client_id: "fixture" } }));
      return true;
    }
    if (url.pathname === "/config.json") {
      res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ drive: "/api", callback: "/auth/callback" }));
      return true;
    }
    if (url.pathname.startsWith("/api/")) {
      if (url.pathname === "/api/tree/file") reads.push(decodeURIComponent(url.searchParams.get("path") ?? ""));
      const target = new URL(url.pathname.replace(/^\/api/, "") + url.search, node);
      const upstream = httpRequest(target, { method: req.method, headers: { ...req.headers, host: target.host } }, (answer) => {
        res.writeHead(answer.statusCode, { ...answer.headers, "cross-origin-resource-policy": "same-origin" });
        answer.pipe(res);
      });
      upstream.on("error", () => res.writeHead(502).end());
      req.pipe(upstream);
      return true;
    }
    // Served by `dx serve`: the page as it comes from there.
    if (root.startsWith("http")) {
      const target = new URL(url.pathname + url.search, root);
      const upstream = httpRequest(target, { method: req.method, headers: { ...req.headers, host: target.host } }, (answer) => {
        res.writeHead(answer.statusCode, { ...answer.headers, "cross-origin-opener-policy": "same-origin", "cross-origin-embedder-policy": "require-corp" });
        answer.pipe(res);
      });
      upstream.on("error", () => res.writeHead(502).end());
      req.pipe(upstream);
      return true;
    }
    return false;
  };
  const server = await serve(root.startsWith("http") ? "/nonexistent" : root, toNode);
  // The /sync WebSocket, handed to the node as it came.
  server.on("upgrade", (req, socket, head) => {
    if (!req.url.startsWith("/api/")) return socket.destroy();
    const target = new URL(node);
    const upstream = tcpConnect(Number(target.port), target.hostname, () => {
      const lines = [`${req.method} ${req.url.replace(/^\/api/, "")} HTTP/1.1`];
      for (let n = 0; n < req.rawHeaders.length; n += 2) {
        const [name, value] = [req.rawHeaders[n], req.rawHeaders[n + 1]];
        lines.push(`${name}: ${/^host$/i.test(name) ? target.host : value}`);
      }
      upstream.write(lines.join("\r\n") + "\r\n\r\n");
      if (head.length) upstream.write(head);
      upstream.pipe(socket);
      socket.pipe(upstream);
    });
    upstream.on("error", () => socket.destroy());
    socket.on("error", () => upstream.destroy());
  });
  // The network gone: nothing answers at this address any more, and what was open is cut.
  const sockets = new Set();
  server.on("connection", (socket) => { sockets.add(socket); socket.on("close", () => sockets.delete(socket)); });
  const cut = async () => {
    const closed = new Promise((done) => server.close(done));
    for (const socket of sockets) socket.destroy();
    await closed;
  };
  // And back, at the same address.
  const { port } = server.address();
  const back = () => new Promise((done) => server.listen(port, "127.0.0.1", done));
  return { server, reads, cut, back, origin: `http://127.0.0.1:${port}` };
}

// A file of the node's tree, as the page reads it.
async function stored(node, path) {
  const answer = await fetch(`${node}/tree/file?space=${SPACE}&path=${encodeURIComponent(path)}`);
  return answer.ok ? await answer.text() : null;
}

// A page driven by the keyboard and the mouse, as a person does.
async function person(origin, size, tag) {
  const { page, errors, close } = await browser();
  const evaluate = async (expression) => (await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result.value;
  const until = async (expression, ms = 20000) => {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      if (await evaluate(`!!(${expression})`)) return true;
      await nowait(100);
    }
    return false;
  };
  const shot = async (name) => {
    const { data } = await page("Page.captureScreenshot", { format: "png" });
    await writeFile(join(shots, `${size.name}-${tag}-${name}.png`), Buffer.from(data, "base64"));
  };
  const centre = (selector) => evaluate(`(() => { const r = document.querySelector(${JSON.stringify(selector)})?.getBoundingClientRect(); return r ? { x: r.x + r.width / 2, y: r.y + r.height / 2 } : null; })()`);
  const click = async (selector) => {
    // A cell below a panel's fold is scrolled to first, as a person would.
    await evaluate(`document.querySelector(${JSON.stringify(selector)})?.scrollIntoView({ block: "nearest", behavior: "instant" })`);
    const at = await centre(selector);
    if (!at) return false;
    await page("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
    await page("Input.dispatchMouseEvent", { type: "mousePressed", x: at.x, y: at.y, button: "left", clickCount: 1 });
    await page("Input.dispatchMouseEvent", { type: "mouseReleased", x: at.x, y: at.y, button: "left", clickCount: 1 });
    return true;
  };
  // A key as the page's keymap reads it: `ctrl` held for Ctrl+K and the like.
  const key = async (name, ctrl = false) => {
    const text = name.length === 1 && !ctrl ? name : undefined;
    const code = name.length === 1 ? `Key${name.toUpperCase()}` : name;
    const virtual = name.length === 1 ? name.toUpperCase().charCodeAt(0) : { Enter: 13, Escape: 27 }[name] ?? 0;
    const held = { key: name, code, windowsVirtualKeyCode: virtual, modifiers: ctrl ? 2 : 0 };
    await page("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", text, ...held });
    await page("Input.dispatchKeyEvent", { type: "keyUp", ...held });
    await nowait(80);
  };
  await page("Emulation.setDeviceMetricsOverride", { width: size.width, height: size.height, deviceScaleFactor: size.scale, mobile: size.mobile });
  const open = async () => {
    // A visit of its own, as in a new tab: only a reload comes back to what the tab showed.
    if (await evaluate(`location.origin === ${JSON.stringify(new URL(origin).origin)}`)) {
      await evaluate("sessionStorage.clear()");
      await page("Page.navigate", { url: "about:blank" });
      await until(`location.href === "about:blank"`);
    }
    await page("Page.navigate", { url: `${origin}/editor${tag === "written" ? "?fixture" : ""}` });
    return until(`document.querySelector("[data-keyflow-window]")`, 40000);
  };
  const engraved = `[...document.querySelectorAll('[data-slot-centre="chart"] svg, [data-slot-centre="chart"] canvas')].some((e) => e.getBoundingClientRect().height > 100)`;
  const saved = (kind = "saved") => until(`document.querySelector('[data-save="${kind}"]')`, 20000);
  // The first chord of bar 1, as its anchor says it to the accessibility tree.
  const firstChord = () => evaluate(`document.querySelector('[data-anchor][data-kind="chord"][data-bar="1"]')?.getAttribute("aria-label") ?? null`);
  // The first beat of bar 1 pressed, then a chord typed over it (Ctrl+K, the name, Enter).
  const edit = async (name) => {
    const bar = '[data-anchor][data-kind="bar"][data-bar="1"]';
    await until(bar);
    const at = await evaluate(`(() => { const r = document.querySelector(${JSON.stringify(bar)}).getBoundingClientRect(); return { x: r.x + r.width * 0.1, y: r.y + r.height / 2 }; })()`);
    for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await page("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: 1 });
    await nowait(300);
    await key("k", true);
    await nowait(200);
    for (const letter of name) await key(letter);
    await key("Enter");
  };
  const home = () => click('[data-tab="Home"]');
  // Files picked in Import's file input, as a person picks them in the browser's dialog.
  const pick = async (...files) => {
    const input = await page("Runtime.evaluate", { expression: `document.querySelector("[data-import-input]")` });
    if (!input.result.objectId) return false;
    await page("DOM.setFileInputFiles", { objectId: input.result.objectId, files });
    return true;
  };
  // Files dropped on Home, where the page is.
  const drop = async (...files) => {
    const at = await evaluate(`(() => { const r = document.querySelector("[data-home]").getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + 120 }; })()`);
    const data = { items: [], files, dragOperationsMask: 1 };
    for (const type of ["dragEnter", "dragOver", "drop"]) await page("Input.dispatchDragEvent", { type, x: at.x, y: at.y, data });
  };
  return { page, errors, close, evaluate, until, shot, click, key, open, engraved, saved, firstChord, edit, home, centre, pick, drop };
}

// A song with a recording beside it plays both; one whose recording is missing plays the piano and says why.
async function playsARecording(root, node, put) {
  const site = await accountSite(root, node);
  const desktop = sized("desktop");
  const at = (what) => `account: playback: ${what}`;
  const dir = await mkdtemp(join(tmpdir(), "keyflow-web-songs-"));
  const ben = await person(site.origin, desktop, "p");
  try {
    // The songs as a tree, put the way the seed was (a folder at a time).
    const songs = join(dir, "Studio", "Songs");
    for (const folder of ["Tide Table/Media", "Dune Way"]) await mkdir(join(songs, folder), { recursive: true });
    await copyFile(join(process.env.KEYFLOW_SONGS, "Tide Table.session"), join(songs, "Tide Table", "Tide Table.session"));
    await copyFile(join(process.env.KEYFLOW_SONGS, "Dune Way.session"), join(songs, "Dune Way", "Dune Way.session"));
    await copyFile(process.env.TAKE_MP3, join(songs, "Tide Table", "Media", "take.mp3"));
    execFileSync(put[0], [...put.slice(1), join(dir, "Studio")], { stdio: "ignore" });
    await nowait(2000);
    check(at("the page opens"), await ben.open());
    check(at("Home lists both songs"), await ben.until(`document.querySelector('[data-library-chart="Tide Table"]') && document.querySelector('[data-library-chart="Dune Way"]')`, 20000));
    const soundFetches = () => ben.evaluate(`performance.getEntriesByType("resource").map((r) => r.name).filter((n) => /take\\.mp3|\\/engine\\//.test(n)).length`);
    check(at("opening a song fetches nothing of its sound"), (await ben.click('[data-library-chart="Tide Table"]')) && (await ben.until(ben.engraved)) && (await soundFetches()) === 0);
    await nowait(500);

    // Tide Table: the piano and its recording.
    const started = Date.now();
    await ben.click('[data-title-button="play"]');
    const state = () => ben.evaluate(`(() => { const e = globalThis.keyflowEngine; return e ? { levels: e.levels(), silent: e.silent(), position: e.position(), recordings: [...e.recordings.entries()] } : null; })()`);
    let both = null;
    while (Date.now() - started < 30000) {
      const now = await state();
      if (now && now.levels.piano > 0.001 && now.levels.recording > 0.001) {
        both = { ms: Date.now() - started, now };
        break;
      }
      await nowait(100);
    }
    check(at("the recording and the piano are both heard"), both !== null, both ? `${both.ms} ms from the press` : JSON.stringify(await state()));
    const now = await state();
    check(at("the recording is found, once"), now?.recordings.length === 1 && now.recordings[0][1] === "ready", JSON.stringify(now?.recordings));
    check(at("nothing is said of why it is silent"), now?.silent === null, JSON.stringify(now?.silent));
    console.log(`  recording: both heard ${both?.ms} ms from the press, the recording peak ${now?.levels.recording.toFixed(3)}, the piano's ${now?.levels.piano.toFixed(3)}`);
    // The take is a 440 Hz sine whose peak is -27.1 dB (0.0442; ffmpeg's volumedetect), 44.1 kHz in a 48 kHz
    // context, at the default mix (both full): heard at its own level, whatever the rates.
    check(at("the recording is heard at its own level (the file's peak, 0.0442), resampled"), now?.levels.recording > 0.038 && now.levels.recording < 0.052, now?.levels.recording.toFixed(4));
    await ben.shot("recording");
    await ben.click('[data-title-button="stop"]');
    check(at("stopped"), await ben.until(`globalThis.keyflowEngine.position() === null`, 3000));

    // Dune Way: the recording isn't there.
    await ben.home();
    check(at("Home again"), await ben.until(`document.querySelector('[data-library-chart="Dune Way"]')`, 10000));
    await ben.click('[data-library-chart="Dune Way"]');
    check(at("the second song opens engraved"), await ben.until(ben.engraved));
    await nowait(500);
    check(at("the first song's recording is let go"), await ben.until(`![...globalThis.keyflowEngine.recordings.keys()].some((id) => id.includes("take.mp3"))`, 5000));
    await ben.evaluate(`globalThis.keyflowEngine.levels(true).piano`);
    await ben.click('[data-title-button="play"]');
    const said = await ben.until(`document.body.innerText.includes("gone.mp3")`, 20000);
    check(at("a recording that isn't there is said on the page, by name"), said);
    check(at("and the piano plays on, alone"), (await ben.until(`globalThis.keyflowEngine.levels().piano > 0.001`, 20000)) && (await state()).levels.recording === 0, JSON.stringify((await state())?.levels));
    check(at("the engine says why too"), /gone\.mp3/.test((await state())?.silent ?? ""), JSON.stringify((await state())?.silent));
    await ben.shot("missing");
    await ben.click('[data-title-button="stop"]');
    // Back to the first: what was wrong with the other song isn't said of it, and its recording comes again.
    await ben.home();
    await ben.click('[data-library-chart="Tide Table"]');
    check(at("back on the first song, its recording is here again and the other's isn't spoken of"), await ben.until(`[...globalThis.keyflowEngine.recordings.values()].join() === "ready" && globalThis.keyflowEngine.silent() === null`, 15000), JSON.stringify(await state()));
  } finally {
    check(at("the console has no errors"), ben.errors.length === 0, ben.errors.slice(0, 5).join(" | "));
    await ben.close();
    site.server.close();
    await rm(dir, { recursive: true, force: true });
  }
}

async function account(root, node, put, elsewhere) {
  const site = await accountSite(root, node);
  const desktop = sized("desktop");
  const tag = "account";
  const at = (what) => `account: ${what}`;
  const ben = await person(site.origin, desktop, "a");
  try {
    check(at("the page opens"), await ben.open());
    // Signed in (the node needs none): Home lists the song, none read.
    check(at("Home lists the account's song"), await ben.until(`document.querySelector('[data-library-chart="Harbor Lights"]')`));
    check(at("Home says whose songs these are"), await ben.until(`document.querySelector("[data-library-banner]")?.textContent.includes("Your songs")`));
    check(at("no song was read to list it"), site.reads.filter((path) => path.endsWith(".session")).length === 0, site.reads.join(", "));
    await ben.shot("home");
    // Opening reads it.
    await ben.click('[data-library-chart="Harbor Lights"]');
    check(at("the song opens engraved"), await ben.until(ben.engraved));
    check(at("it was read when opened"), site.reads.some((path) => path === SONG), site.reads.join(", "));
    check(at("nothing is said of saving before a change"), await ben.evaluate(`!document.querySelector("[data-save]")`));
    const before = await stored(node, SONG);
    await ben.shot("opened");
    // Another device adds a track to the song while it is open here, before the page has written
    // anything: the page's chord edit then commutes with it, and is merged in, never written over.
    const putElsewhere = async () => {
      const dir = await mkdtemp(join(tmpdir(), "keyflow-web-elsewhere-"));
      await copyFile(elsewhere, join(dir, "Harbor Lights.session"));
      execFileSync(put[0], [...put.slice(1), join(dir, "Harbor Lights.session"), "Studio/Songs/Harbor Lights"], { stdio: "ignore" });
      await rm(dir, { recursive: true, force: true });
      await nowait(1500);
    };
    await putElsewhere();
    // An edit saves by itself.
    const chordBefore = await ben.firstChord();
    await ben.edit("Am");
    check(at("the edit, over a change made elsewhere, is merged in and said"), await ben.saved("merged"));
    const after = await stored(node, SONG);
    check(at("the song on Drive changed"), after !== null && after !== before);
    check(at("it is still the song, with its chart as the typed document"), after?.includes("chart-sections") === true);
    check(at("their track is kept, not written over"), after?.includes("Keys") === true);
    const chordAfter = await ben.firstChord();
    check(at("the first chord changed"), chordAfter !== chordBefore, `${chordBefore} -> ${chordAfter}`);
    await ben.shot("saved");
    // A new chart is a song.
    await ben.home();
    check(at("Home again"), await ben.until(`document.querySelector("[data-home]")`));
    const create = async () => {
      await ben.click('[data-action="chart.new"]');
      await ben.until(`document.querySelector("[data-untitled]")`);
    };
    const nameIt = async (name) => {
      await ben.click('[data-opening="title"]');
      await ben.until(`document.activeElement === document.querySelector("[data-name-input]")`);
      await ben.page("Input.insertText", { text: name });
      await pressed(ben, "Enter", "Enter", 0);
      await ben.until(`!document.querySelector("[data-name-input]")`);
    };
    await create();
    check(at("a new chart opens"), await ben.until(ben.engraved));
    await nowait(1500);
    check(at("empty, it isn't kept"), (await stored(node, "Studio/Songs/Untitled/Untitled.session")) === null);
    await ben.edit("G");
    check(at("it is saved by itself"), await ben.saved());
    const made = await stored(node, "Studio/Songs/Untitled/Untitled.session");
    check(at("it is Studio/Songs/Untitled/Untitled.session, with its chart as the typed document"), made?.includes("chart-sections") === true);
    await ben.home();
    await create();
    check(at("a second new chart"), await ben.until(ben.engraved));
    await ben.edit("D");
    check(at("a name taken gets a number, never an overwrite"), await ben.until(`true`) && (await (async () => { await ben.saved(); return stored(node, "Studio/Songs/Untitled 2/Untitled 2.session"); })()) !== null);
    check(at("the first is as it was"), (await stored(node, "Studio/Songs/Untitled/Untitled.session")) === made);
    await ben.home();
    await create();
    await nameIt("Quiet Harbor");
    check(at("a new chart named on its page is still open, its placeholder gone"), await ben.until(`!document.querySelector("[data-untitled]")`));
    await ben.saved();
    const QUIET = "Studio/Songs/Untitled 3/Untitled 3.session";
    check(at("it is kept, with its name in it"), (await stored(node, QUIET))?.includes("Quiet Harbor") === true);
    // A copy of it: a song of its own, the first as it was.
    const original = await stored(node, QUIET);
    await ben.click('[data-anchor][data-kind="bar"][data-bar="1"]');
    await pressed(ben, "d", "KeyD", 2 | 1);
    check(at("Make a copy asks its name, one offered"), await ben.until(`document.activeElement === document.querySelector("[data-name-input]") && document.activeElement?.value === "Quiet Harbor copy"`));
    await ben.shot("make-a-copy");
    await pressed(ben, "Enter", "Enter", 0);
    check(at("the copy opens"), (await ben.until(`!document.querySelector("[data-name-input]")`)) && (await ben.until(ben.engraved)) && (await ben.saved()));
    const copied = await stored(node, "Studio/Songs/Quiet Harbor copy/Quiet Harbor copy.session");
    check(at("the copy is a song of its own on Drive, with its own title"), copied?.includes("Quiet Harbor copy") === true && copied.includes("chart-sections"));
    check(at("the chart it was copied from is as it was"), (await stored(node, QUIET)) === original);
    // Reload: the edit is there.
    check(at("the page opens again"), await ben.open());
    check(at("Home lists the songs it made"), await ben.until(`document.querySelector('[data-library-chart="Untitled 2"]') && document.querySelector('[data-library-chart="Quiet Harbor"]') && document.querySelector('[data-library-chart="Untitled"]')`));
    await ben.click('[data-library-chart="Harbor Lights"]');
    check(at("the edited song opens again"), await ben.until(ben.engraved));
    check(at("the edit survived the reload"), (await ben.until(`document.querySelector('[data-anchor][data-kind="chord"][data-bar="1"]')`)) && (await ben.firstChord()) === chordAfter, `first chord ${await ben.firstChord()}, was ${chordAfter}`);
    await ben.shot("reloaded");

    // The same song changed elsewhere again, over what the page has written: the page's next edit
    // overlaps it, so it is kept as a second, clearly named song, and the original is left as it is.
    await putElsewhere();
    const theirs = await stored(node, SONG);
    await ben.edit("Bm");
    check(at("an overlapping change is kept as a copy and said"), await ben.saved("kept-as-copy"));
    check(at("the said copy is named for it"), await ben.evaluate(`document.querySelector('[data-save="kept-as-copy"]')?.textContent.includes("Harbor Lights (your changes)")`));
    const copy = await stored(node, "Studio/Songs/Harbor Lights (your changes)/Harbor Lights (your changes).session");
    check(at("the copy is on Drive with the page's edit"), copy?.includes("chart-sections") === true);
    check(at("the original is as it was left"), (await stored(node, SONG)) === theirs);
    await ben.shot("merged");
    // The same account on a phone: Home, a song, nothing wider than the page.
    const phone = await person(site.origin, sized("phone"), "a");
    try {
      check(at("phone: the page opens"), await phone.open());
      check(at("phone: Home lists the songs"), await phone.until(`document.querySelector('[data-library-chart="Harbor Lights"]')`));
      await phone.shot("home");
      await phone.click('[data-library-chart="Harbor Lights"]');
      check(at("phone: the song opens engraved"), await phone.until(phone.engraved));
      await phone.shot("opened");
      check(at("phone: nothing is wider than the page"), await phone.evaluate(`document.documentElement.scrollWidth <= window.innerWidth + 1`));
    } finally {
      await phone.close();
    }
  } finally {
    await ben.shot("last").catch(() => {});
    check(at("the console has no errors"), ben.errors.length === 0, ben.errors.slice(0, 5).join(" | "));
    await ben.close();
    site.server.close();
  }
}

// ── Editing: tempo and meter of a song, undone and reloaded; the keys a browser keeps ──────────

// A key pressed with the modifiers a page sees (Alt 1, Ctrl 2, Meta 4, Shift 8); true when the
// page took it (preventDefault), which is the only way a page keeps a key from the browser.
async function pressed(ben, key, code, modifiers) {
  const virtual = key.length === 1 ? key.toUpperCase().charCodeAt(0) : 0;
  const held = { key, code, windowsVirtualKeyCode: virtual, modifiers };
  await ben.evaluate(`window.__taken = null; window.__saw = (e) => { window.__taken = e.defaultPrevented; }; addEventListener("keydown", window.__saw, false)`);
  await ben.page("Input.dispatchKeyEvent", { type: "rawKeyDown", ...held });
  await ben.page("Input.dispatchKeyEvent", { type: "keyUp", ...held });
  await nowait(150);
  const taken = await ben.evaluate(`window.__taken`);
  await ben.evaluate(`removeEventListener("keydown", window.__saw, false)`);
  return taken;
}

async function editing(root, node, put, elsewhere) {
  const site = await accountSite(root, node);
  const at = (what) => `editing: ${what}`;
  // The song's tempo and meter are typed in Info, on a phone (the desktop's display is dragged).
  const phone = await person(site.origin, sized("phone"), "e");
  try {
    check(at("the page opens"), await phone.open());
    await phone.until(`document.querySelector('[data-library-chart="Harbor Lights"]')`);
    await phone.click('[data-library-chart="Harbor Lights"]');
    check(at("the song opens engraved"), await phone.until(phone.engraved));
    await phone.click("[data-phone=bars]");
    await phone.click('.as-pill [role=tab][aria-label="Info"]');
    check(at("Info has the song's tempo and meter"), await phone.until(`document.querySelector('[data-song="tempo"]') && document.querySelector('[data-song="meter"]')`));
    const field = (mark) => phone.evaluate(`document.querySelector('[data-song="${mark}"]')?.value ?? null`);
    const type = async (mark, text) => {
      await phone.click(`[data-song="${mark}"]`);
      await phone.evaluate(`document.querySelector('[data-song="${mark}"]').select()`);
      await phone.page("Input.insertText", { text });
      await phone.key("Enter");
      await nowait(500);
    };
    const tempoBefore = await field("tempo");
    const meterBefore = await field("meter");
    const before = await stored(node, SONG);
    await phone.shot("before");
    // The tempo: the song's own, one undo step, saved.
    const newTempo = String(Number(tempoBefore) === 97 ? 103 : 97);
    await type("tempo", newTempo);
    check(at(`the tempo is set to ${newTempo}`), (await field("tempo")) === newTempo, `${tempoBefore} -> ${await field("tempo")}`);
    // (A phone says Saved in its line, not in a mark: the song on Drive is what is looked at.)
    let timed = null;
    for (let n = 0; n < 60 && (timed === null || timed === before); n++) {
      await nowait(250);
      timed = await stored(node, SONG);
    }
    check(at("it is saved by itself"), timed !== null && timed !== before);
    check(at("the song on Drive changed, and is still the song"), timed !== null && timed !== before && timed.includes("chart-sections"));
    await phone.shot("tempo");
    // Undone in one step: the tempo, and the page, are as they were.
    await phone.click("[data-phone=undo]");
    await nowait(500);
    check(at("Undo takes the tempo back in one step"), (await field("tempo")) === tempoBefore, `${await field("tempo")} (was ${tempoBefore})`);
    await phone.click("[data-phone=redo]");
    await nowait(500);
    check(at("Redo puts it again"), (await field("tempo")) === newTempo, await field("tempo"));
    await nowait(2500);
    // Reloaded: the tempo is the one set.
    check(at("the page opens again"), await phone.open());
    await phone.until(`document.querySelector('[data-library-chart="Harbor Lights"]')`);
    await phone.click('[data-library-chart="Harbor Lights"]');
    check(at("the song opens again"), await phone.until(phone.engraved));
    await phone.click("[data-phone=bars]");
    await phone.click('.as-pill [role=tab][aria-label="Info"]');
    await phone.until(`document.querySelector('[data-song="tempo"]')`);
    check(at("the tempo survived the reload"), (await field("tempo")) === newTempo, `${await field("tempo")}, set ${newTempo}`);
    await phone.shot("reloaded");
    // A line of the chart's heading, typed and left without Enter: kept, on the page and on Drive.
    const line = `document.querySelector('[data-header="Subtitle"]')`;
    check(at("the heading's fields are a finger's height, and don't zoom the page"), await phone.evaluate(`${line}.getBoundingClientRect().height >= 40 && parseFloat(getComputedStyle(${line}).fontSize) >= 16`));
    await phone.evaluate(`${line}.focus()`);
    await phone.page("Input.insertText", { text: "By the Water" });
    await phone.click('.as-pill [role=tab][aria-label="Chart"]');
    await nowait(2500);
    check(at("a subtitle typed and left is kept"), (await stored(node, SONG)).includes("By the Water"));
    await phone.shot("subtitle-left");
    await phone.click('.as-pill [role=tab][aria-label="Info"]');
    await phone.until(`document.querySelector('[data-song="tempo"]')`);
    // The meter: taken when the bars still fit, refused with its reason when they don't; never silent.
    await type("meter", "3/4");
    const said = await phone.evaluate(`document.querySelector("[data-phone-said]")?.textContent ?? ""`);
    const meterNow = await field("meter");
    check(at("a meter is either set or refused with a reason"), meterNow === "3/4" || /fit|bars|recorded|marker|change/.test(said), `${meterBefore} -> ${meterNow}: ${said}`);
    console.log(`  meter 3/4 on the fixture song: ${meterNow === "3/4" ? "taken" : `refused: ${said}`}`);
    await phone.shot("meter");
    await type("meter", "7/8");
    const refused = await phone.evaluate(`document.querySelector("[data-phone-said]")?.textContent ?? ""`);
    console.log(`  meter 7/8 on the fixture song: ${(await field("meter")) === "7/8" ? "taken" : `refused: ${refused}`}`);
    await phone.shot("meter-7-8");
    // Kept before the page is closed: what comes after edits the song in this meter, every run.
    const inSeven = (await field("meter")) === "7/8";
    await nowait(2500);
    check(at("the last meter typed is kept"), !inSeven || (await stored(node, SONG)).includes("7/8"));
  } finally {
    check(at("phone: the console has no errors"), phone.errors.length === 0, phone.errors.slice(0, 5).join(" | "));
    await phone.close();
  }

  // The keys: each Keyflow key a page can take is taken (preventDefault), in each state the page can
  // be in; those a browser keeps (Ctrl or ⌘ with T, N, W) have a second key, Alt+Shift, that works.
  const ben = await person(site.origin, sized("desktop"), "k");
  try {
    check(at("keys: the page opens"), await ben.open());
    await ben.until(`document.querySelector('[data-library-chart="Harbor Lights"]')`);
    await ben.click('[data-library-chart="Harbor Lights"]');
    check(at("keys: the song opens engraved"), await ben.until(ben.engraved));
    const CTRL = 2, ALT = 1, SHIFT = 8;
    const taken = [["z", "KeyZ", CTRL], ["z", "KeyZ", CTRL | SHIFT], ["y", "KeyY", CTRL], ["k", "KeyK", CTRL], ["l", "KeyL", CTRL], ["e", "KeyE", CTRL], ["d", "KeyD", CTRL], ["u", "KeyU", CTRL], ["b", "KeyB", CTRL], ["i", "KeyI", CTRL]];
    const states = { "the page as it opens": async () => {}, "after the chart is pressed": async () => { await ben.click('[data-anchor][data-kind="bar"][data-bar="1"]'); await nowait(300); } };
    for (const [state, enter] of Object.entries(states)) {
      await enter();
      for (const [key, code, modifiers] of taken) {
        const label = `${modifiers & SHIFT ? "Shift+" : ""}Ctrl+${key.toUpperCase()}`;
        const took = await pressed(ben, key, code, modifiers);
        check(at(`keys: ${label} is taken (${state})`), took === true, String(took));
        await ben.key("Escape");
      }
    }
    // Transpose: the key and every chord a semitone up, one undo step; its palette cell; down again.
    const symbols = () => ben.evaluate(`[...document.querySelectorAll('[data-anchor][data-kind="chord"]')].map((e) => e.getAttribute("aria-label")).join("|")`);
    const page = '[data-anchor][data-kind="bar"][data-bar="1"]';
    const written = await symbols();
    const moves = async (what, act, wanted) => {
      await act();
      const done = await ben.until(`(${wanted})([...document.querySelectorAll('[data-anchor][data-kind="chord"]')].map((e) => e.getAttribute("aria-label")).join("|"))`);
      check(at(`transpose: ${what}`), done, `${written.slice(0, 90)} -> ${(await symbols()).slice(0, 90)}`);
    };
    const was = `(now) => now === ${JSON.stringify(written)}`;
    await ben.click(page);
    await nowait(300);
    await moves("Ctrl+Shift+Up moves every chord", async () => check(at("transpose: Ctrl+Shift+Up is taken"), (await pressed(ben, "ArrowUp", "ArrowUp", CTRL | SHIFT)) === true), `(now) => { const a = now.split("|"), b = ${JSON.stringify(written)}.split("|"); return a.length === b.length && a.every((chord, n) => chord !== b[n]); }`);
    await ben.shot("transposed");
    await moves("Undo takes it back in one step", () => pressed(ben, "z", "KeyZ", CTRL), was);
    await moves("the palette's Transpose down moves it", () => ben.click('[data-palette="chart.transpose-down"]'), `(now) => now !== ${JSON.stringify(written)}`);
    await ben.shot("transposed-down");
    await moves("and up again is the chart as written", () => ben.click('[data-palette="chart.transpose-up"]'), was);
    // A long rest: three bars selected, the verse's two and the chorus's one, made rests, then taken back.
    const bars = () => ben.evaluate(`document.querySelectorAll('[data-anchor][data-kind="bar"]').length`);
    const had = await bars();
    await ben.click(page);
    await nowait(300);
    for (let n = 0; n < 2; n++) await pressed(ben, "ArrowRight", "ArrowRight", SHIFT);
    await moves("Long rest writes the selected bars as rests, one a section", () => ben.click('[data-palette="bars.long-rest"]'), `(now) => now !== ${JSON.stringify(written)} && now.split("|").length < ${written.split("|").length}`);
    check(at("long rest: every bar of it is still a bar"), (await bars()) === had, `${had} -> ${await bars()}`);
    await ben.shot("long-rest");
    await moves("Undo brings the three bars' chords back", () => pressed(ben, "z", "KeyZ", CTRL), was);
    // A crescendo over two bars: its cell lit on the bar it starts from, then taken back.
    const lit = (wanted) => ben.until(`document.querySelector('[data-palette="mark.hairpin.crescendo"]')?.dataset.lit === "${wanted}"`);
    await ben.click(page);
    await nowait(300);
    await pressed(ben, "ArrowRight", "ArrowRight", SHIFT);
    await ben.click('[data-palette="mark.hairpin.crescendo"]');
    check(at("hairpin: Crescendo goes on the selected bars"), await lit(true));
    await ben.shot("hairpin");
    await pressed(ben, "z", "KeyZ", CTRL);
    check(at("hairpin: Undo takes it off"), await lit(false));
    // A dynamic goes on the selected beat: its cell is lit there, and not on the beat beside it.
    const loud = (wanted) => ben.until(`document.querySelector('[data-palette="mark.dynamic.mf"]')?.dataset.lit === "${wanted}"`);
    await ben.click(page);
    await nowait(300);
    await pressed(ben, "ArrowRight", "ArrowRight", 0);
    await ben.click('[data-palette="mark.dynamic.mf"]');
    check(at("dynamics: mf goes on the selected beat"), await loud(true));
    await ben.shot("beat-dynamic");
    await pressed(ben, "ArrowLeft", "ArrowLeft", 0);
    check(at("dynamics: and not on the beat before it"), await loud(false));
    await pressed(ben, "z", "KeyZ", CTRL);
    // A bar of 2/4 in the song's meter: its own cell lit, not the lasting one; with a marcato on its chord.
    const cell = (id) => ben.evaluate(`document.querySelector('[data-palette="${id}"]')?.dataset.lit ?? ""`);
    const short = (wanted) => ben.until(`document.querySelector('[data-palette="mark.one-bar.2-4"]')?.dataset.lit === "${wanted}"`);
    await ben.click(page);
    await nowait(300);
    await ben.click('[data-palette="mark.one-bar.2-4"]');
    check(at("one bar's meter: 2/4 is this bar's only"), (await short(true)) && (await cell("mark.meter.2-4")) === "false");
    const signs = `document.querySelectorAll('[data-anchor][data-kind="mark"][data-bar="1"]').length`;
    const bare = await ben.evaluate(signs);
    // From the short bar's last beat, where the selection went, to its chord on beat 1.
    await pressed(ben, "ArrowLeft", "ArrowLeft", 0);
    await ben.click('[data-palette="chord.marcato"]');
    check(at("marcato: it is drawn on the selected chord"), await ben.until(`${signs} === ${bare + 1}`), `${bare} -> ${await ben.evaluate(signs)}`);
    await ben.shot("one-bar-marcato");
    await pressed(ben, "z", "KeyZ", CTRL);
    await pressed(ben, "z", "KeyZ", CTRL);
    check(at("one bar's meter: Undo takes it off"), await short(false));
    // Two instruments' cues typed on a bar, both there; then taken back.
    const cues = `document.querySelectorAll('[data-anchor][data-kind="cue"][data-bar="1"]').length`;
    const cued = await ben.evaluate(cues);
    for (const cue of ["@drums Fill", "@keys Pad"]) {
      await ben.click(page);
      await nowait(300);
      await ben.click('[data-palette="chart.cue"]');
      for (const letter of cue) await pressed(ben, letter, /[a-z]/i.test(letter) ? `Key${letter.toUpperCase()}` : letter === " " ? "Space" : "Digit2", 0);
      await pressed(ben, "Enter", "Enter", 0);
      await nowait(300);
    }
    check(at("cues: the drums' and the keys' are both on the bar"), await ben.until(`${cues} === ${cued + 2}`), `${cued} -> ${await ben.evaluate(cues)}`);
    await ben.shot("two-cues");
    await pressed(ben, "z", "KeyZ", CTRL);
    await pressed(ben, "z", "KeyZ", CTRL);
    check(at("cues: Undo twice takes them back"), await ben.until(`${cues} === ${cued}`));
    // Two verses typed on a bar, each its own row; both taken back.
    const sing = async (words) => {
      await ben.click(page);
      await nowait(300);
      await pressed(ben, "l", "KeyL", CTRL);
      for (const letter of words) await pressed(ben, letter, /[a-z]/i.test(letter) ? `Key${letter.toUpperCase()}` : letter === " " ? "Space" : letter === "." ? "Period" : `Digit${letter}`, 0);
      await pressed(ben, "Enter", "Enter", 0);
      await nowait(500);
    };
    await sing("First words");
    await sing("2. Second words");
    const details = `document.querySelector('[data-panel="inspector"]')?.innerText ?? ""`;
    const infoWas = await ben.evaluate(`!!document.querySelector('[data-panel="inspector"]')`);
    const info = () => pressed(ben, "i", "KeyI", CTRL);
    if (!infoWas) await info();
    check(at("verses: the bar has the words of both"), await ben.until(`(${details}).includes("2. Second words") && (${details}).includes("First words")`), (await ben.evaluate(details)).replace(/\s+/g, " ").slice(-160));
    await ben.shot("verses");
    await pressed(ben, "z", "KeyZ", CTRL);
    await pressed(ben, "z", "KeyZ", CTRL);
    check(at("verses: Undo twice takes them back"), await ben.until(`(${details}).length > 0 && !(${details}).includes("words")`));
    // A chord pushed a sixteenth early, then an eighth in its place, then back on its beat.
    const early = (words) => ben.until(`(${details}).includes(${JSON.stringify(words)})`);
    await ben.click('[data-anchor][data-kind="bar"][data-bar="2"]');
    await nowait(300);
    for (let n = 0; n < 4 && !(await ben.evaluate(`/Beat\\s+1\\b/.test(${details})`)); n++) {
      await pressed(ben, "ArrowLeft", "ArrowLeft", 0);
      await nowait(200);
    }
    await ben.click('[data-palette="chord.push-sixteenth"]');
    check(at("push: a sixteenth early, from the palette"), await early("pushed a sixteenth"), (await ben.evaluate(details)).replace(/\s+/g, " ").slice(0, 160));
    await ben.shot("push-sixteenth");
    await pressed(ben, "'", "Quote", 0);
    check(at("push: ' makes it an eighth"), (await early("pushed an eighth")) && !(await ben.evaluate(`(${details}).includes("sixteenth")`)));
    await pressed(ben, "'", "Quote", 0);
    check(at("push: ' again puts it on its beat"), await ben.until(`(${details}).includes("Chord") && !(${details}).includes("pushed")`));
    await ben.click('[data-palette="chord.pull"]');
    check(at("pull: an eighth late, from the palette"), await early("pulled an eighth"), (await ben.evaluate(details)).replace(/\s+/g, " ").slice(-160));
    await ben.shot("pull");
    await ben.click('[data-palette="chord.pull"]');
    check(at("pull: pressed again, it is on its beat"), await ben.until(`(${details}).includes("Chord") && !(${details}).includes("pulled")`));
    for (let n = 0; n < 5; n++) await pressed(ben, "z", "KeyZ", CTRL);
    // The chorus's first chord, over the barline into the verse: still bar 3's own, and put back.
    await ben.click('[data-anchor][data-kind="bar"][data-bar="3"]');
    await nowait(300);
    for (let n = 0; n < 4 && !(await ben.evaluate(`/Beat\\s+1\\b/.test(${details})`)); n++) {
      await pressed(ben, "ArrowLeft", "ArrowLeft", 0);
      await nowait(200);
    }
    await pressed(ben, "'", "Quote", 0);
    check(at("push: a section's first chord"), (await early("pushed an eighth")) && (await ben.until(`document.querySelector('[data-anchor][data-kind="chord"][data-bar="3"]')`)));
    await ben.shot("push-section");
    await pressed(ben, "z", "KeyZ", CTRL);
    check(at("push: Undo puts it back"), await ben.until(`(${details}).includes("Chord") && !(${details}).includes("pushed")`));
    // The clef, chosen in Info: treble, then bass again.
    const clef = (name) => ben.until(`document.querySelector('[data-clef="${name}"]')?.dataset.lit === "true"`);
    await ben.click('[data-clef="treble"]');
    check(at("clef: Treble is the chart's"), await clef("treble"));
    await ben.shot("clef-treble");
    await ben.click('[data-clef="bass"]');
    check(at("clef: Bass is again"), await clef("bass"));
    // Printed: the chart alone, a sheet of paper for each of its pages; the page is itself again after.
    await ben.evaluate(`window.print = () => { window.printed = document.title; }`);
    await ben.click('[data-hand-out="chart.print"]');
    check(at("print: the print dialog is asked for, under the chart's name"), await ben.until(`window.printed === "Harbor Lights"`), await ben.evaluate(`window.printed ?? "not asked"`));
    const sheets = await ben.evaluate(`document.querySelectorAll("#keyflow-paper svg").length`);
    const pdf = Buffer.from((await ben.page("Page.printToPDF", { preferCSSPageSize: true, printBackground: true })).data, "base64");
    if (shots) await writeFile(join(shots, "print.pdf"), pdf);
    const printed = (pdf.toString("latin1").match(/\/Type\s*\/Page\b(?!s)/g) ?? []).length;
    check(at("print: every page of the chart is one sheet"), sheets > 0 && printed === sheets, `${sheets} pages, ${printed} sheets`);
    await ben.click(page);
    check(at("print: the next press puts the page back"), await ben.until(`!document.getElementById("keyflow-paper") && document.title !== "Harbor Lights"`));
    // Saved as a file: its name and what is in it.
    await ben.evaluate(`HTMLAnchorElement.prototype.click = async function () { const text = await (await fetch(this.href)).text(); window.kept = { name: this.download, text }; }`);
    await ben.click('[data-hand-out="chart.save-file"]');
    check(at("save as .kf: the chart is the file"), await ben.until(`window.kept?.name === "Harbor Lights.kf" && window.kept.text.startsWith("Harbor Lights")`), await ben.evaluate(`JSON.stringify(window.kept ?? null)?.slice(0, 120)`));
    // Shown for a B♭ instrument: a tone higher on the page, the chart itself and its key as written.
    const key = () => ben.evaluate(`document.querySelector('[data-panel="inspector"]')?.innerText.match(/Chord\\s+(\\S+)/)?.[1] ?? ""`);
    await ben.click(page);
    await nowait(300);
    const chordWas = await key();
    await moves("shown for B♭, the page reads a tone higher", () => ben.click('[data-shown-for="Bb"]'), `(now) => { const a = now.split("|"), b = ${JSON.stringify(written)}.split("|"); return a.length === b.length && a.every((chord, n) => chord !== b[n]); }`);
    check(at("shown for B♭: the chart is as written"), chordWas !== "" && (await key()) === chordWas, `${chordWas} -> ${await key()}`);
    await ben.shot("shown-for-bb");
    await ben.click(page);
    await nowait(300);
    await pressed(ben, "Delete", "Delete", 0);
    await nowait(500);
    await moves("shown for B♭: the page isn't edited, and as written is the chart again", () => ben.click('[data-shown-for="Written"]'), was);
    if (!infoWas) await info();
    await ben.click('[data-anchor][data-kind="bar"][data-bar="1"]');
    await nowait(300);
    // The second keys: Alt+Shift with T (Text), N (a new chart), 1 (Home), 2 (Chart), 3 (a triplet).
    // The page is pressed first each time, as a person has it in hand (a key goes to what has focus).
    const bar = '[data-anchor][data-kind="bar"][data-bar="1"]';
    const grab = async () => { await ben.click(bar); await nowait(300); };
    const second = async (key, code) => {
      const took = await pressed(ben, key, code, ALT | SHIFT);
      check(at(`keys: Alt+Shift+${key} is taken`), took === true, String(took));
      await nowait(300);
    };
    await grab();
    await second("T", "KeyT");
    check(at("keys: Alt+Shift+T is the Text input mode"), await ben.until(`(({ lit, now } = {}) => lit === "true" && now === "Text")(document.querySelector('[data-tool="way"]')?.dataset)`));
    // The text pane follows the page's selection and must not take the keyboard with it.
    check(at("keys: the page still has the keyboard"), await ben.evaluate(`document.activeElement?.hasAttribute("data-engraved-page")`), await ben.evaluate(`document.activeElement?.className`));
    await grab();
    await second("1", "Digit1");
    check(at("keys: Alt+Shift+1 is Home"), await ben.until(`document.querySelector("[data-home]")`));
    await ben.shot("home-by-key");
    await ben.click("[data-home]");
    await second("2", "Digit2");
    check(at("keys: Alt+Shift+2 is the chart again"), await ben.until(ben.engraved));
    await grab();
    await second("3", "Digit3");
    await grab();
    await second("N", "KeyN");
    check(at("keys: Alt+Shift+N is a new chart, at once"), await ben.until(`document.querySelector("[data-untitled]") && !document.querySelector("[data-name-chart]")`));
    await ben.shot("new-chart");
    check(at("keys: a chart just opened has the keyboard on its page"), await ben.until(`document.activeElement?.hasAttribute("data-engraved-page")`), await ben.evaluate(`document.activeElement?.className`));
    await ben.shot("new-by-key");
    await ben.click(bar);
    // What is said of them: the help sheet and the tooltips name the key a person can press here.
    await pressed(ben, "?", "Slash", SHIFT);
    check(at("keys: the help sheet opens"), await ben.until(`document.querySelector("[data-help]")`));
    check(at("keys: it says which keys a browser keeps"), await ben.evaluate(`!!document.querySelector("[data-help-browser]")`));
    check(at("keys: it lists Alt+Shift+T and Alt+Shift+N, not the keys a browser keeps"), await ben.evaluate(`(() => { const t = document.querySelector("[data-help]").innerText; return t.includes("Alt+Shift+T") && t.includes("Alt+Shift+N") && !/Ctrl[+][TN](?![a-z])/.test(t); })()`), await ben.evaluate(`document.querySelector("[data-help]").innerText.slice(0, 400)`));
    await ben.shot("help");
    await ben.key("Escape");
    const tips = await ben.evaluate(`[...document.querySelectorAll("[title]")].map((e) => e.getAttribute("title")).filter((t) => t.includes("+"))`);
    check(at("keys: no tooltip names a key the browser keeps"), tips.every((tip) => !/Ctrl\+(Shift\+)?[TNW]\)/.test(tip)), tips.filter((tip) => /Ctrl\+(Shift\+)?[TNW]\)/.test(tip)).join(" | "));
    check(at("keys: the Text tooltip says Alt+Shift+T"), tips.some((tip) => tip.includes("Alt+Shift+T")), tips.slice(0, 8).join(" | "));
  } finally {
    check(at("keys: the console has no errors"), ben.errors.length === 0, ben.errors.slice(0, 5).join(" | "));
    await ben.close();
    site.server.close();
  }
}

// ── Import: files of each format brought in, a broken one refused ──────────

const fixtures = (path) => fileURLToPath(new URL(`../../features/music/${path}`, import.meta.url));
const FILES = {
  kf: fixtures("keyflow/keyflow-lang/fixtures/charts/paper-boats.kf"),
  kf2: fixtures("keyflow/keyflow-lang/fixtures/charts/two-roads.kf"),
  cho: fixtures("chord-charts/keyflow-import/fixtures/lantern-road.cho"),
  xml: fixtures("chord-charts/keyflow-import/fixtures/paper-lanterns.musicxml"),
  mxl: fixtures("chord-charts/keyflow-import/fixtures/paper-lanterns.mxl"),
};

async function imports(root, node, size, tag) {
  const site = await accountSite(root, node);
  const at = (what) => `import ${size.name}: ${what}`;
  const ben = await person(site.origin, size, tag);
  const song = (title) => `Studio/Songs/${title}/${title}.session`;
  try {
    check(at("the page opens"), await ben.open());
    check(at("Home has Import"), await ben.until(`document.querySelector('[data-action="chart.import"]') && document.querySelector("[data-import-input]")`));
    await ben.shot("import-home");
    // One .kf: it opens, engraved, and is a song of the account, saved by itself.
    check(at("a .kf is picked"), await ben.pick(FILES.kf));
    check(at("the .kf opens engraved"), await ben.until(ben.engraved, 30000));
    check(at("the .kf is a song on Drive, as its chart's typed document"), await (async () => { await ben.saved(); return (await stored(node, song("Paper Boats")))?.includes("chart-sections") === true; })());
    await ben.shot("import-kf-opened");
    // One ChordPro file: it opens, and what it can't bring over is on Home.
    await ben.home();
    check(at("Home again"), await ben.until(`document.querySelector("[data-home]")`));
    check(at("a ChordPro file is picked"), await ben.pick(FILES.cho));
    check(at("the ChordPro file opens engraved"), await ben.until(ben.engraved, 30000));
    await ben.saved();
    check(at("it is the song 'Lantern Road'"), (await stored(node, song("Lantern Road")))?.includes("chart-sections") === true);
    await ben.home();
    check(at("Home says what the ChordPro file left out"), await ben.until(`document.querySelector('[data-import-came="Lantern Road"] [data-import-lost]')`));
    await ben.shot("import-cho-report");
    // Several at once, a broken one among them: Home lists them, counts, and says which failed and why.
    const dir = await mkdtemp(join(tmpdir(), "keyflow-web-import-"));
    const broken = join(dir, "broken.musicxml");
    await writeFile(broken, "<score-partwise><part-list><score-part id=\"P1\"><part-name>Pia");
    const junk = join(dir, "junk.cho");
    await writeFile(junk, Buffer.from([0xff, 0xfe, 0x00, 0x01, 0x02]));
    const before = await stored(node, song("Paper Lanterns"));
    check(at("several files are picked"), await ben.pick(FILES.xml, FILES.mxl, broken, junk));
    check(at("Home counts them: two came in, two didn't"), await ben.until(`document.querySelector("[data-import-report=done]")?.textContent.includes("2 charts came in, 2 files didn't")`, 30000), await ben.evaluate(`document.querySelector("[data-import-report]")?.textContent ?? "no report"`));
    check(at("it stays on Home"), await ben.evaluate(`!!document.querySelector("[data-home]")`));
    check(at("the broken file is listed with its reason"), await ben.evaluate(`document.querySelector('[data-import-failed="broken.musicxml"]')?.textContent.includes("Nothing was changed") === true`));
    check(at("the junk file is listed with its reason"), await ben.evaluate(`!!document.querySelector('[data-import-failed="junk.cho"]')`));
    check(at("what the MusicXML left out is listed"), await ben.evaluate(`!!document.querySelector('[data-import-came] [data-import-lost]')`));
    await ben.saved().catch(() => {});
    await ben.shot("import-several");
    check(at("the same title twice became two songs"), (await stored(node, song("Paper Lanterns")))?.includes("chart-sections") === true && (await stored(node, song("Paper Lanterns 2")))?.includes("chart-sections") === true && before === null);
    check(at("a file that doesn't read made no song"), (await stored(node, song("broken"))) === null && (await stored(node, song("junk"))) === null);
    // A second pick of the same files: numbered, nothing overwritten.
    const first = await stored(node, song("Lantern Road"));
    await ben.pick(FILES.cho);
    check(at("the same ChordPro file again is 'Lantern Road 2'"), await ben.until(ben.engraved, 30000));
    await ben.saved();
    check(at("it is a song of its own"), (await stored(node, song("Lantern Road 2")))?.includes("chart-sections") === true);
    check(at("the first is as it was"), (await stored(node, song("Lantern Road"))) === first);
    // Dropped on Home: the same.
    await ben.home();
    await ben.drop(FILES.kf2);
    check(at("a file dropped on Home opens too"), await ben.until(ben.engraved, 30000));
    await ben.saved();
    check(at("it is a song on Drive"), (await stored(node, song("Two Roads")))?.includes("chart-sections") === true);
    // Reload: all of them are in the library.
    check(at("the page opens again"), await ben.open());
    check(at("Home lists everything that came in"), await ben.until(["Paper Boats", "Lantern Road", "Lantern Road 2", "Paper Lanterns", "Paper Lanterns 2", "Two Roads"].map((t) => `document.querySelector('[data-library-chart="${t}"]')`).join(" && ")));
    await ben.shot("import-reloaded");
    await ben.click('[data-library-chart="Paper Lanterns"]');
    check(at("an imported song opens again, engraved"), await ben.until(ben.engraved, 30000));
    check(at("nothing is wider than the page"), await ben.evaluate(`document.documentElement.scrollWidth <= window.innerWidth + 1`));
    await rm(dir, { recursive: true, force: true });
  } finally {
    await ben.shot("import-last").catch(() => {});
    check(at("the console has no errors"), ben.errors.length === 0, ben.errors.slice(0, 5).join(" | "));
    await ben.close();
    site.server.close();
  }
}

// The same account on a phone: Home's Import with several files, its report, and nothing wider than the page.
async function importsOnAPhone(root, node) {
  const site = await accountSite(root, node);
  const at = (what) => `import phone: ${what}`;
  const phone = await person(site.origin, sized("phone"), "i");
  try {
    check(at("the page opens"), await phone.open());
    check(at("Import is on Home"), await phone.until(`document.querySelector('[data-action="chart.import"]')`));
    await phone.shot("import-home");
    const dir = await mkdtemp(join(tmpdir(), "keyflow-web-import-"));
    const broken = join(dir, "broken.mxl");
    await writeFile(broken, "PK\x03\x04 not really a zip");
    check(at("files are picked"), await phone.pick(FILES.xml, FILES.cho, broken));
    check(at("Home counts them"), await phone.until(`document.querySelector("[data-import-report=done]")?.textContent.includes("2 charts came in, 1 file didn't")`, 30000));
    check(at("the broken zip is listed with its reason"), await phone.evaluate(`document.querySelector('[data-import-failed="broken.mxl"]')?.textContent.includes("Nothing was changed") === true`));
    await nowait(500);
    await phone.shot("import-report");
    check(at("nothing is wider than the page"), await phone.evaluate(`document.documentElement.scrollWidth <= window.innerWidth + 1`));
    await rm(dir, { recursive: true, force: true });
  } finally {
    check(at("the console has no errors"), phone.errors.length === 0, phone.errors.slice(0, 5).join(" | "));
    await phone.close();
    site.server.close();
  }
}

// Nobody signed in: the page opens on Home, where Sign in is, and Import says what signing in does.
// The page and the songs it last had, opened with no network at all; then an edit made there, kept once it is back.
async function noNetwork(root, node, size) {
  const site = await accountSite(root, node);
  const at = (what) => `no network, ${size.name}: ${what}`;
  const ben = await person(site.origin, size, "away");
  try {
    check(at("the page opens"), await ben.open());
    // The worker has the page, and each song is kept, never opened.
    const kept = `(async () => { const page = await (await caches.open("keyflow-page")).keys(), songs = await (await caches.open("kept-drive")).keys(); return page.some((r) => r.url.endsWith(".wasm")) && songs.some((r) => decodeURIComponent(r.url).includes("version/") && r.url.endsWith(".session")); })()`;
    let there = false;
    for (const end = Date.now() + 40000; !there && Date.now() < end; await nowait(300)) there = await ben.evaluate(kept);
    check(at("the page and the songs are kept on the device"), there, await ben.evaluate(`(async () => JSON.stringify((await Promise.all((await caches.keys()).map(async (n) => (await (await caches.open(n)).keys()).map((r) => decodeURIComponent(r.url).slice(-70))))).flat()))()`));
    await site.cut();
    check(at("it opens again with nothing answering"), await ben.open());
    const banner = `document.querySelector("[data-library-banner]")?.textContent ?? ""`;
    check(at("Home says so"), await ben.until(`(${banner}).includes("No connection")`), await ben.evaluate(banner));
    await ben.shot("home");
    await ben.click('[data-library-chart="Harbor Lights"]');
    check(at("a song never opened here opens, engraved"), await ben.until(ben.engraved, 30000));
    await ben.shot("chart");
    // A phone's chart is alone at first, a tap showing the rest: edited on the desktop's.
    if (size.mobile) return;
    const drives = await stored(node, SONG);
    const was = await ben.firstChord();
    await ben.edit("Am");
    check(at("it is edited"), await ben.until(`document.querySelector('[data-anchor][data-kind="chord"][data-bar="1"]')?.getAttribute("aria-label") !== ${JSON.stringify(was)}`), `${was} -> ${await ben.firstChord()}`);
    check(at("and said not to be saved yet, in words"), (await ben.saved("failed")) && (await ben.evaluate(`document.querySelector("[data-save=failed]").textContent.includes("no connection")`)), await ben.evaluate(`document.querySelector("[data-save=failed]")?.textContent`));
    // The page gone with the change not written (no warning asked: a phone just kills it), and opened again.
    const gone = () => ben.evaluate(`void (window.onbeforeunload = null)`);
    const mine = await ben.firstChord();
    await gone();
    check(at("closed and opened again, still nothing answering"), (await ben.open()) && (await ben.until(`(${banner}).includes("No connection")`)));
    await ben.click('[data-library-chart="Harbor Lights"]');
    check(at("the change is still in the song"), (await ben.until(ben.engraved, 30000)) && (await ben.firstChord()) === mine, `${mine} -> ${await ben.firstChord()}`);
    await ben.shot("change-kept");
    await gone();
    await site.back();
    check(at("opened again with the network back"), (await ben.open()) && (await ben.until(`(${banner}).includes("Your songs")`)));
    check(at("what the closed page couldn't write is saved by itself"), await ben.saved());
    const now = await stored(node, SONG);
    check(at("on Drive, changed"), now !== null && now !== drives, `${drives?.length} -> ${now?.length} bytes`);
  } finally {
    await ben.close();
    site.server.close();
  }
}

async function signedOut(root, node) {
  const site = await accountSite(root, node, { signedOut: true });
  const at = (what) => `signed out: ${what}`;
  const ben = await person(site.origin, sized("desktop"), "out");
  try {
    check(at("the page opens"), await ben.open());
    check(at("it opens on Home, not on an example chart"), await ben.until(`document.querySelector('[data-keyflow-window="home"]')`));
    check(at("Home has the Sign in banner"), await ben.until(`document.querySelector("[data-library-banner]")?.textContent.includes("Sign in")`));
    check(at("Import takes a file with nobody signed in"), await ben.evaluate(`!!document.querySelector('[data-action="chart.import"] input[type=file], input[data-action="chart.import"]')`));
    await ben.shot("signed-out");
    // A chart made with nobody signed in is there after a reload, the page asking nothing before it goes.
    await ben.click('[data-library-chart="Paper Boats"]');
    check(at("an example opens"), await ben.until(ben.engraved, 30000));
    const was = await ben.firstChord();
    await ben.edit("Am");
    check(at("a change to it is saved in this browser"), await ben.saved());
    const mine = await ben.firstChord();
    check(at("opened again"), (await ben.open()) && (await ben.until(`document.querySelector('[data-library-chart="Paper Boats"]')`)));
    await ben.click('[data-library-chart="Paper Boats"]');
    check(at("the change is still there"), (await ben.until(ben.engraved, 30000)) && mine !== was && (await ben.firstChord()) === mine, `${was} -> ${mine} -> ${await ben.firstChord()}`);
    await ben.page("Page.navigate", { url: `${site.origin}/editor?fixture` });
    check(at("?fixture still opens on a chart"), await ben.until(ben.engraved, 40000));
    check(at("the console has no errors"), ben.errors.length === 0, ben.errors.slice(0, 5).join(" | "));
    // Nothing of an account here, and no network: said so, in a line.
    for (const end = Date.now() + 40000; Date.now() < end; await nowait(300)) if (await ben.evaluate(`(async () => (await (await caches.open("keyflow-page")).keys()).some((r) => r.url.endsWith(".wasm")))()`)) break;
    await site.cut();
    check(at("with no network it still opens"), await ben.open());
    const banner = `document.querySelector("[data-library-banner]")?.textContent ?? ""`;
    check(at("and says there is no connection, in a line"), await ben.until(`(${banner}).startsWith("No connection") && (${banner}).length < 120`), await ben.evaluate(banner));
  } finally {
    await ben.close();
    site.server.close();
  }
}

// A person's own marks: the pen out, a line drawn on the page (a finger's on a phone, the mouse's on a
// desktop), taken back and drawn again, there when the page is opened again, and all cleared.
async function marks(origin, size) {
  const { page, errors, close } = await browser();
  const at = (what) => `${size.name}: ${what}`;
  const evaluate = async (expression) => (await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result.value;
  const until = async (expression, ms = 15000) => {
    for (const end = Date.now() + ms; Date.now() < end; await wait(100)) if (await evaluate(`!!(${expression})`)) return true;
    return false;
  };
  const press = (selector) => evaluate(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); e?.click(); return !!e; })()`);
  const count = () => evaluate(`Number(document.querySelector("[data-overlay=ink]")?.dataset.marks ?? -1)`);
  const drawn = (n) => until(`document.querySelector("[data-overlay=ink]")?.dataset.marks === "${n}"`, 4000);
  const shot = async (name) => writeFile(join(shots, `${size.name}-${name}.png`), Buffer.from((await page("Page.captureScreenshot", { format: "png" })).data, "base64"));
  const open = async () => {
    await page("Page.navigate", { url: `${origin}/editor?fixture` });
    if (!(await until(`document.querySelector('[data-library-kind="chart"], [data-engraved-press]')`, 40000))) return false;
    if (isPhone(size.width, size.height)) await press('[data-library-kind="chart"]');
    return until(`document.querySelector('[data-anchor][data-kind="bar"]')`, 20000);
  };
  const draw = async (down) => {
    const r = await evaluate(`(() => { const r = document.querySelector("[data-ink-press]").getBoundingClientRect(); return { x: Math.max(r.x, 0), y: Math.max(r.y, 0), right: Math.min(r.right, innerWidth) }; })()`);
    const y = r.y + down, points = Array.from({ length: 12 }, (_, i) => ({ x: r.x + 60 + ((r.right - r.x - 120) * i) / 11, y: y + (i % 2) * 6 }));
    if (size.mobile) {
      await page("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [points[0]] });
      for (const point of points.slice(1)) await page("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [point] });
      await page("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    } else {
      const mouse = (type, { x, y }) => page("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons: 1, clickCount: 1 });
      await mouse("mousePressed", points[0]);
      for (const point of points.slice(1)) await mouse("mouseMoved", point);
      await mouse("mouseReleased", points[11]);
    }
  };
  try {
    if (size.mobile) await page("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await page("Emulation.setDeviceMetricsOverride", { width: size.width, height: size.height, deviceScaleFactor: size.scale, mobile: size.mobile });
    check(at("a chart to write on opens"), await open());
    await press('[data-action="view.annotate"], [data-title-button="annotate"]');
    check(at("the pen brings its tools"), await until(`document.querySelector("[data-pen-tools]")`, 4000));
    const tools = await evaluate(`[...document.querySelectorAll("[data-pen], [data-colour]")].map((e) => { const r = e.getBoundingClientRect(); return { name: e.dataset.pen ?? e.dataset.colour, x: r.x, right: r.right, bottom: r.bottom, h: r.height }; })`);
    check(at("all of them in the window, a finger's size"), tools.length === 12 && tools.every((t) => t.x >= 0 && t.right <= size.width && t.bottom <= size.height && t.h >= TOUCH), JSON.stringify(tools.filter((t) => t.x < 0 || t.right > size.width || t.bottom > size.height || t.h < TOUCH)));
    await draw(90);
    check(at("a line drawn is a mark on the page"), await drawn(1), `${await count()}`);
    await press('[data-pen="highlighter"]');
    await wait(100);
    await draw(130);
    check(at("and a highlighter's another"), await drawn(2), `${await count()}`);
    await shot("marks");
    await press('[data-pen="undo"]');
    check(at("Undo takes the last back"), await drawn(1), `${await count()}`);
    await press('[data-pen="done"]');
    check(at("Done puts the pen away, the mark still there"), (await until(`!document.querySelector("[data-pen-tools]")`, 4000)) && (await count()) === 1);
    await wait(500);
    check(at("and there when the page is opened again"), (await open()) && (await drawn(1)), `${await count()}`);
    await press('[data-action="view.annotate"], [data-title-button="annotate"]');
    await until(`document.querySelector('[data-pen="clear"]')`, 4000);
    await press('[data-pen="clear"]');
    await until(`document.querySelector('[data-pen="clear-sure"]')`, 4000);
    await press('[data-pen="clear-sure"]');
    check(at("Clear, pressed twice, clears them"), await drawn(0), `${await count()}`);
    check(at("writing on it left no error in the console"), errors.length === 0, errors.slice(0, 3).join(" | "));
  } finally {
    await close();
  }
}

// A chart written in the Text panel and marked from the palette: nothing typed is lost, moved or left
// out unsaid; and on a phone what is said of the editing doesn't lie on the title.
async function written(origin) {
  const at = (what) => `written: ${what}`;
  const ann = await person(origin, sized("desktop"), "written");
  const text = () => ann.evaluate(`document.querySelector("[data-editor-id]")?.innerText.replace(/\\n+/g, "\\n").trim() ?? ""`);
  const held = (name, virtual, modifiers) => ann.page("Input.dispatchKeyEvent", { type: "rawKeyDown", key: name, code: name.length === 1 ? `Key${name.toUpperCase()}` : name, windowsVirtualKeyCode: virtual, modifiers });
  const write = async (chart) => {
    await ann.click("[data-editor-id]");
    await held("a", 65, 2);
    for (const letter of chart) {
      if (letter === "\n") await ann.key("Enter");
      else await ann.page("Input.insertText", { text: letter });
      await nowait(15);
    }
    await nowait(900);
  };
  const beat = async (bar) => {
    await ann.click(`[data-anchor][data-kind="beat"][data-bar="${bar}"][data-beat="1"]`);
    await nowait(300);
  };
  const chart = "Marked\n#F 92bpm 4/4\nCH 4\nBb C F F";
  try {
    check(at("a chart opens"), (await ann.open()) && (await ann.until(ann.engraved, 40000)));
    if (!(await ann.evaluate(`!!document.querySelector("[data-editor-id]")`))) await ann.evaluate(`document.querySelector('[data-title-button="text"], [data-title-button="notes"]')?.click()`);
    await ann.until(`document.querySelector("[data-editor-id]")`);
    const lost = [];
    // A bar selected on the page, then all of it typed over: the page picks other bars meanwhile.
    for (const bar of [3, 1, 2]) {
      await beat(bar);
      await write(chart);
      check(at(`typed whole with bar ${bar} selected`), (await text()) === chart, JSON.stringify(await text()));
    }
    // Everything selected, then a key that leaves the selection: the next letter is typed there, and
    // replaces nothing. After each bar, as the page picks others while the text is typed.
    for (const [bar, key, code, ctrl, before] of [[3, "End", 35, 2, false], [1, "End", 35, 0, false], [2, "ArrowRight", 39, 0, false], [3, "ArrowDown", 40, 0, false], [1, "ArrowLeft", 37, 0, true], [2, "Home", 36, 2, true]]) {
      await beat(bar);
      await write(chart);
      await held("a", 65, 2);
      await held(key, code, ctrl);
      await ann.page("Input.insertText", { text: "x" });
      await nowait(150);
      const got = await text();
      if (got !== (before ? `x${chart}` : `${chart}x`)) lost.push(`${ctrl ? "Ctrl+" : ""}${key}, bar ${bar}: ${JSON.stringify(got)}`);
    }
    check(at("a key after Ctrl+A leaves the selection, and nothing is lost"), lost.length === 0, lost.join(" | "));
    await write(chart);
    await held("a", 65, 2);
    await held("End", 35, 2);
    await ann.page("Input.insertText", { text: " Hm7" });
    await nowait(900);
    check(at("Ctrl+End goes to the end of the text"), (await text()) === `${chart} Hm7`, JSON.stringify(await text()));
    check(at("a word that doesn't read is said"), await ann.until(`document.querySelector("[data-text-problems]")?.textContent.includes("Hm7")`, 4000));
    await ann.shot("unread");
    await write("Marked\n#F 240bpm 4/4\nCH 2\nDmEm F");
    check(at("chords run together are said"), await ann.until(`document.querySelector("[data-text-problems]")?.textContent.includes("run together")`, 4000));
    // Two bars at 240 are two seconds: playing ends with them, and Play starts from the top again.
    await write("Marked\n#F 240bpm 4/4\nCH 2\nDm F");
    await ann.key("Escape");
    await ann.click('[data-title-button="play"]');
    check(at("a short chart plays"), await ann.until(`globalThis.keyflowEngine?.position() > 0.1`, 30000));
    check(at("and stops at its end"), await ann.until(`document.querySelector('[data-title-transport="stopped"]')`, 9000));
    await write(chart);
    await ann.key("Escape");
    const chords = () => ann.evaluate(`[...document.querySelectorAll('[data-anchor][data-kind="chord"]')].map((e) => e.dataset.bar).join()`);
    await beat(1);
    const before = await chords();
    await ann.click('[data-palette="mark.repeat.start"]');
    await nowait(500);
    await beat(4);
    await ann.click('[data-palette="mark.repeat.end"]');
    await nowait(700);
    check(at("a repeat round four bars leaves each its chord"), before !== "" && (await chords()) === before && (await text()).includes(":|"), `${before} -> ${await chords()}: ${await text()}`);
    await ann.shot("repeat");
    check(at("the console has no errors"), ann.errors.length === 0, ann.errors.slice(0, 3).join(" | "));
  } finally {
    await ann.close();
  }
}

// A new chart opens with its first bar selected, before its text is on the page: all its lines are
// there, and typing in one leaves the others.
async function newChartsText(origin) {
  const at = (what) => `new chart's text: ${what}`;
  const ann = await person(origin, sized("desktop"), "new-text");
  const lines = () => ann.evaluate(`[...document.querySelectorAll("[data-editor-id] .cm-line")].map((line) => line.innerText.trim())`);
  const button = (label) => ann.evaluate(`(() => { const b = [...document.querySelectorAll("button")].find((b) => b.innerText.trim() === ${JSON.stringify(label)} && b.getBoundingClientRect().width > 0); if (b) b.dataset.checked = ${JSON.stringify(label)}; return !!b; })()`);
  try {
    await ann.open();
    await ann.until(ann.engraved);
    await ann.home();
    check(at("New chart is on Home"), await ann.until(`[...document.querySelectorAll("button")].some((b) => b.innerText.trim() === "New chart")`, 5000), await ann.evaluate(`[...document.querySelectorAll("button")].map((b) => b.innerText.trim()).filter(Boolean).slice(0, 30).join(" | ")`));
    await button("New chart");
    await ann.click('[data-checked="New chart"]');
    await ann.until(`document.querySelector("[data-untitled]")`);
    await ann.until(`document.querySelector("[data-editor-id] .cm-line")`);
    await nowait(700);
    const all = await lines();
    check(at("its key and section are in it, and no title nobody gave it"), all[0].includes("4/4") && all.some((line) => /^VS\b/.test(line)), JSON.stringify(all));
    await ann.shot("opened");
    await ann.evaluate(`[...document.querySelectorAll("[data-editor-id] .cm-line")].at(-1).dataset.checked = "last"`);
    // One press: the caret goes where it lands, not to the bar selected on the page.
    await ann.click('[data-checked="last"]');
    await nowait(400);
    const caret = await ann.evaluate(`(() => { const s = getSelection(), all = [...document.querySelectorAll("[data-editor-id] .cm-line")]; return { line: all.findIndex((line) => line.contains(s.anchorNode)), last: all.length - 1, held: s.toString() }; })()`);
    check(at("the first press puts the caret where it lands"), caret.line === caret.last && caret.held === "", JSON.stringify(caret));
    await ann.page("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "End", code: "End", windowsVirtualKeyCode: 35 });
    for (const letter of " G C") {
      await ann.page("Input.insertText", { text: letter });
      await nowait(60);
    }
    await nowait(900);
    const typed = await lines();
    check(at("typing at its end leaves the lines above"), typed.length === all.length && typed.slice(0, -1).join() === all.slice(0, -1).join() && typed.at(-1) === `${all.at(-1)} G C`.trim(), JSON.stringify(typed));
    await ann.shot("typed");
    check(at("the console has no errors"), ann.errors.length === 0, ann.errors.slice(0, 3).join(" | "));
  } finally {
    await ann.close();
  }
}

// The page loaded again (a reload, or a phone that had let it go) comes back to what it showed.
async function reloads(origin, size) {
  const at = (what) => `${size.name}, a reload: ${what}`;
  const ann = await person(origin, size, "reload");
  const shown = () => ann.evaluate(`(document.querySelector("[data-home]") ? "home" : "chart") + document.querySelectorAll('[data-anchor][data-kind="bar"]').length`);
  // Home, by the phone's pill (a tap on the chart alone brings it) or the window's tab.
  const home = async () => {
    if (size.mobile && !(await ann.evaluate(`!!document.querySelector('.as-pill [role=tab]')`))) {
      for (const type of ["touchStart", "touchEnd"]) await ann.page("Input.dispatchTouchEvent", { type, touchPoints: type === "touchStart" ? [{ x: size.width / 2, y: size.height / 2 }] : [] });
      await ann.until(`document.querySelector('.as-pill [role=tab]')`, 5000);
      await nowait(400);
    }
    await ann.click('.as-pill [role=tab][aria-label="Home"], [data-tab="Home"]');
    await ann.until(`document.querySelector("[data-home]")`, 5000);
  };
  const reload = async () => {
    await ann.page("Page.reload", {});
    await nowait(500);
    await ann.until(`document.querySelector("[data-keyflow-window]")`, 40000);
    await nowait(1500);
  };
  try {
    await ann.open();
    await nowait(1500);
    const started = await shown();
    await home();
    await ann.until(`document.querySelector('[data-library-kind="chart"]')`);
    const other = await ann.evaluate(`(() => { const all = [...document.querySelectorAll('[data-library-kind="chart"]')]; all.at(-1).dataset.checked = "other"; return all.length; })()`);
    check(at("the library has another chart"), other > 1, String(other));
    await ann.click('[data-checked="other"]');
    check(at("a chart opens"), await ann.until(ann.engraved));
    await nowait(500);
    const was = await shown();
    await reload();
    await ann.until(ann.engraved, 5000);
    check(at("it comes back to the chart"), was !== "chart0" && (await shown()) === was, `${was} -> ${await shown()}`);
    await ann.shot("again");
    await home();
    check(at("Home is up"), await ann.evaluate(`!!document.querySelector("[data-home]")`));
    await nowait(300);
    await reload();
    check(at("left from Home, it starts as a new visit does"), (await shown()) === started, `${started} -> ${await shown()}`);
    check(at("the console has no errors"), ann.errors.length === 0, ann.errors.slice(0, 3).join(" | "));
  } finally {
    await ann.close();
  }
}

// A chord selected on a phone and another typed over it with the phone's keyboard: the field there has
// the old one selected as the page does, so the new one is in its place; two run together aren't a chord.
async function typedOver(origin) {
  const at = (what) => `phone, a chord typed over another: ${what}`;
  const ann = await person(origin, sized("phone"), "over");
  const field = `document.querySelector("[data-touch-typing] input")`;
  const held = () => ann.evaluate(`(() => { const f = ${field}; return f && { text: f.value, over: f.value.slice(f.selectionStart, f.selectionEnd), capitals: f.autocapitalize }; })()`);
  const first = `document.querySelector('[data-anchor][data-kind="chord"][data-bar="1"]')?.getAttribute("aria-label") ?? ""`;
  const type = async (letters) => {
    for (const letter of letters) {
      await ann.page("Input.insertText", { text: letter });
      await nowait(120);
    }
  };
  const opens = async () => {
    await ann.click('[data-anchor][data-kind="beat"][data-bar="1"][data-beat="1"]');
    await nowait(400);
    // The palette to write with has no "…": Select's has the row.
    await ann.click('[data-touch-key="pane-Select"]');
    await ann.until(`document.querySelector('[data-touch-key="more"]')`, 3000);
    await ann.click('[data-touch-key="more"]');
    await ann.until(`document.querySelector('[data-menu-row="chord.type"]')`, 3000);
    await ann.click('[data-menu-row="chord.type"]');
    return (await ann.until(`document.activeElement === ${field}`, 5000)) && (await ann.until(`${field}.selectionEnd > ${field}.selectionStart`, 2000));
  };
  try {
    await ann.open();
    await ann.until(`document.querySelector('[data-library-kind="chart"]')`);
    await ann.click('[data-library-kind="chart"]');
    check(at("a chart opens"), await ann.until(`document.querySelector('[data-anchor][data-kind="chord"][data-bar="1"]')`));
    await nowait(500);
    await ann.click('[data-phone="edit"]');
    await ann.until(`document.querySelector('[data-touch-key="pane-Select"]')`, 5000);
    for (const chord of ["C", "Dm", "F#m7"]) {
      const opened = await opens(), was = await held();
      check(at(`the chord there is selected in the field, before ${chord}`), opened && was?.text !== "" && was?.over === was?.text, JSON.stringify(was));
      await type(chord);
      const typed = await held();
      check(at(`${chord} is what the field holds`), typed?.text === chord, JSON.stringify(typed));
      await ann.key("Enter");
      check(at(`${chord} is on the chart`), await ann.until(`(${first}).startsWith("Chord ${chord},")`, 5000), await ann.evaluate(first));
    }
    await opens();
    check(at("the keyboard's capitals end with the root"), ["words", "none"].includes((await held())?.capitals), JSON.stringify(await held()));
    await type("CDm");
    await ann.key("Enter");
    await nowait(500);
    check(at("two chords run together stay in the field"), (await held())?.text === "CDm" && (await ann.evaluate(first)).startsWith("Chord F#m7,"), `${JSON.stringify(await held())} ${await ann.evaluate(first)}`);
    check(at("and are said"), await ann.until(`document.querySelector("[data-phone-said]")?.innerText.includes("isn't a chord")`, 5000));
    await ann.shot("refused");
    // The rest itself selected in a new chart, not its beat: a chord key there once stopped the app.
    // What was typed isn't kept, and leaving would be asked about, for ever.
    await ann.evaluate(`void (window.onbeforeunload = null)`);
    await ann.open();
    await ann.until(`document.querySelector('.as-round[aria-label="New chart"]')`);
    await ann.click('.as-round[aria-label="New chart"]');
    const rest = '[data-anchor][data-kind="rest"][data-bar="1"]';
    const places = (anchor) => ann.evaluate(`(() => { const r = document.querySelector('${anchor}').getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
    const tap = async (anchor) => {
      const { x, y } = await places(anchor);
      await ann.page("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
      await ann.page("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      await nowait(500);
    };
    await ann.until(`document.querySelector('${rest}')`);
    // A new chart opens with its keys out: the pencil would put them away.
    if (!(await ann.until(`document.querySelector('[data-touch-key="pane-Select"]')`, 3000))) await ann.click('[data-phone="edit"]');
    check(at("a new chart has its keys out"), await ann.until(`document.querySelector('[data-touch-key="pane-Select"]')`, 5000));
    await ann.click('[data-touch-key="pane-Select"]');
    await nowait(500);
    await tap(rest);
    const told = `document.querySelector("[data-touch-told]")?.innerText ?? ""`;
    check(at("a rest is selected"), await ann.until(`(${told}).includes("Rest")`, 3000), await ann.evaluate(told));
    await ann.click('[data-touch-key="way"]');
    await ann.until(`document.querySelector('[data-touch-key="degree-1"]')`, 3000);
    await ann.click('[data-touch-key="degree-1"]');
    check(at("a chord key puts a chord on it"), await ann.until(`(${first}).startsWith("Chord C,")`, 5000), await ann.evaluate(first));
    await nowait(500);
    await tap('[data-anchor][data-kind="chord"][data-bar="1"]');
    await ann.click('[data-touch-key="degree-2"]');
    check(at("and another in its place"), await ann.until(`(${first}).startsWith("Chord Dm,")`, 5000), await ann.evaluate(first));
    check(at("and the app goes on"), !(await ann.evaluate(`!!document.querySelector("#keyflow-stopped")`)));
    check(at("the console has no errors"), ann.errors.length === 0, ann.errors.slice(0, 3).join(" | "));
  } finally {
    await ann.close();
  }
}

// The account's song shared by a link: made in Info, opened by somebody with no
// account in a browser of their own, edited on both sides, and taken back. The
// node has to know links' guests (its /orgs says `meets`); one that doesn't
// has none offered, which is checked instead.
async function sharing(root, node) {
  const site = await accountSite(root, node);
  const at = (what) => `sharing: ${what}`;
  const knows = (await (await fetch(`${node}/orgs`)).json()).meets === true;
  const [ann, ben, cal] = await Promise.all([person(site.origin, sized("desktop"), "owner"), person(site.origin, sized("desktop"), "guest"), person(site.origin, sized("phone"), "looks")]);
  // Links are made signed in; this node has no issuer and takes any token.
  const tokens = JSON.stringify({ issuer: "http://127.0.0.1:9", client_id: "fixture", access_token: "fixture", refresh_token: null, expires_at: 1e15, sign_in: "fixture" });
  const info = `document.querySelector('[data-share]')`;
  const showsInfo = async (who) => {
    const open = `document.querySelector('[data-panel="inspector"]')`;
    if (!(await who.evaluate(`!!${open}`))) await pressed(who, "i", "KeyI", 2);
    check(at("Info opens"), await who.until(open, 5000));
    return who.until(info, 5000);
  };
  const visits = async (who, address) => {
    await who.page("Page.navigate", { url: address });
    return who.until(who.engraved, 40000);
  };
  const has = (who, chord) => who.until(`[...document.querySelectorAll('[data-anchor][data-kind="chord"]')].some((e) => e.getAttribute("aria-label")?.includes("Chord ${chord},"))`, 15000);
  try {
    await ann.page("Page.addScriptToEvaluateOnNewDocument", { source: `localStorage.setItem("drive:auth", ${JSON.stringify(tokens)})` });
    check(at("the page opens"), await ann.open());
    await ann.click('[data-library-chart="Harbor Lights"]');
    check(at("the song opens engraved"), await ann.until(ann.engraved));
    if (!knows) {
      check(at("a Drive that can't yet has no links offered"), !(await showsInfo(ann)));
      await ann.shot("not-yet");
      return;
    }
    check(at("Info offers links"), await showsInfo(ann));
    const link = async (kind) => {
      await ann.click(`[data-share="${kind}"]`);
      await ann.until(`document.querySelector('[data-share-link="${kind}"] input')`);
      return ann.evaluate(`document.querySelector('[data-share-link="${kind}"] input')?.value ?? null`);
    };
    const edit = await link("edit");
    const view = await link("view");
    check(at("both links are there"), edit?.includes("/editor#share=") && view?.includes("/editor#share="));
    await ann.evaluate(`document.querySelector("[data-share-link]").scrollIntoView({ block: "center" })`);
    await ann.shot("links");
    const opened = await Promise.all([visits(ben, edit), visits(cal, view)]);
    check(at("each opens the chart, with no account"), opened.every(Boolean));
    await nowait(4000);
    await ben.shot("opened");
    await cal.shot("opened");
    await ann.edit("Am");
    check(at("the owner's edit reaches who may edit"), await has(ben, "Am"));
    check(at("and who may look"), await has(cal, "Am"));
    await ben.edit("Dm");
    check(at("the guest's edit reaches the owner"), await has(ann, "Dm"));
    check(at("and is said to be saved"), await ben.saved());
    check(at("and is in the song on Drive"), await (async () => {
      for (let n = 0; n < 60; n += 1) {
        if ((await stored(node, SONG))?.includes("Dm")) return true;
        await nowait(250);
      }
      return false;
    })());
    await ann.shot("together");
    await cal.shot("together");
    // Taken back: whoever is in is put out, and it opens nothing any more.
    await ann.click('[data-share-link="edit"] [data-share-remove]');
    check(at("a link taken back is off the list"), await ann.until(`!document.querySelector('[data-share-link="edit"]')`));
    await nowait(6000);
    await ann.edit("Em");
    await nowait(2000);
    check(at("whoever came by it hears nothing more"), !(await ben.evaluate(`(document.querySelector('[data-anchor][data-kind="chord"][data-bar="1"]')?.getAttribute("aria-label") ?? "").includes("Em")`)));
    check(at("who came by the other still does"), await has(cal, "Em"));
    await ben.page("Page.reload", {});
    check(at("and it opens nothing"), await ben.until(`document.querySelector("[data-library-banner]")?.textContent.includes("doesn't open a chart")`));
    await ben.shot("gone");
    for (const [who, name] of [[ann, "the owner's"], [cal, "the guest's"]]) check(at(`${name} console has no errors`), who.errors.length === 0, who.errors.slice(0, 3).join(" | "));
  } finally {
    await Promise.all([ann.close(), ben.close(), cal.close()]);
    site.server.close();
  }
}

await mkdir(shots, { recursive: true });
const server = root.startsWith("http") ? null : await serve(root);
const origin = server ? `http://127.0.0.1:${server.address().port}` : root;
// Each width in a browser of its own, side by side.
const only = process.env.ONLY?.split(",");
// PARTS=walks,marks,written,new-text,typed-over,reload,stops,account,editing,recording,imports,sharing,signed-out,no-network: only these, so that
// two runs, each with a node of its own (keyflow-drive.sh's port), share the time.
const parts = process.env.PARTS?.split(",");
const part = (name) => !parts || parts.includes(name);
await Promise.all(sizes.filter((size) => part("walks") && (!only || only.includes(size.name))).map((size) => walk(origin, size).catch((why) => check(`${size.name}: the walk went through`, false, String(why?.stack ?? why).split("\n").slice(0, 3).join(" | ")))));
// Playback, a phone's and a desktop's (each its own browser), after the walks.
await Promise.all(["phone", "desktop"].filter((name) => part("walks") && (!only || only.includes(name))).map((name) => plays(origin, sized(name)).catch((why) => check(`${name}: playback went through`, false, String(why?.stack ?? why).split("\n").slice(0, 3).join(" | ")))));
// Writing on a chart, the same.
await Promise.all(["phone", "landscape", "desktop"].filter((name) => part("marks") && (!only || only.includes(name))).map((name) => marks(origin, sized(name)).catch((why) => check(`${name}: writing on a chart went through`, false, String(why?.stack ?? why).split("\n").slice(0, 3).join(" | ")))));
if (part("written")) await written(origin).catch((why) => check("written: it went through", false, String(why?.stack ?? why)));
if (part("new-text")) await newChartsText(origin).catch((why) => check("new chart's text: it went through", false, String(why?.stack ?? why)));
if (part("typed-over")) await typedOver(origin).catch((why) => check("a chord typed over another: it went through", false, String(why?.stack ?? why)));
for (const name of ["phone", "desktop"]) if (part("reload")) await reloads(origin, sized(name)).catch((why) => check(`${name}, a reload: it went through`, false, String(why?.stack ?? why)));
if (part("stops")) await stops(origin).catch((why) => check("a fault: the check went through", false, String(why?.stack ?? why).split("\n").slice(0, 3).join(" | ")));
server?.close();
if (process.env.DRIVE_NODE) {
  const put = (process.env.DRIVE_PUT ?? "").split(" ").filter(Boolean);
  if (part("account")) await account(root, process.env.DRIVE_NODE, put, process.env.KEYFLOW_ELSEWHERE);
  if (part("editing")) await editing(root, process.env.DRIVE_NODE);
  if (part("recording") && process.env.KEYFLOW_SONGS && process.env.TAKE_MP3) await playsARecording(root, process.env.DRIVE_NODE, put);
  if (part("imports")) await imports(root, process.env.DRIVE_NODE, sized("desktop"), "i");
  if (part("imports")) await importsOnAPhone(root, process.env.DRIVE_NODE);
  if (part("sharing")) await sharing(root, process.env.DRIVE_NODE);
  if (part("signed-out")) await signedOut(root, process.env.DRIVE_NODE);
  if (part("no-network")) await noNetwork(root, process.env.DRIVE_NODE, sized("desktop"));
  if (part("no-network")) await noNetwork(root, process.env.DRIVE_NODE, sized("phone"));
} else {
  console.log("skip account pass: no DRIVE_NODE (tests/web/keyflow-drive.sh sets one up)");
}
const failed = results.filter((result) => !result.passed).length;
console.log(`${results.length - failed}/${results.length} passed; shots in ${shots}`);
process.exit(failed ? 1 : 0);
