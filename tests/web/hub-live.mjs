// FastTrackStudio deployed (docs/apps.md, "FastTrackStudio"): the organiser's
// flow in the public demo sandbox on the real Drive (a new set, two songs, a
// key, a player on the lineup, Open in, saved across a reload), then Send's
// link for that player opened in a fresh browser at a desktop's and a phone's
// width: their page, a chart engraved, Play. Making a link needs a member of
// the org signed in: in the sandbox Drive refuses it, and the musician's half
// runs with HUB_LINK (a link made by hand) instead.
//
//   node tests/web/hub-live.mjs [shots dir]     (HUB_ORIGIN, default https://app.fasttrackstudio.app)
//   HUB_LINK=https://app.fasttrackstudio.app/s/<org>/<token> node tests/web/hub-live.mjs
//
// Before the name resolves to the host, point Chrome at it: CHROME=<a wrapper adding
// --host-resolver-rules="MAP app.fasttrackstudio.app <ip>" --ignore-certificate-errors>.
import { browser, check, results } from "./hub-check.mjs";
import { writeFile, mkdir } from "node:fs/promises";
const origin = process.env.HUB_ORIGIN ?? "https://app.fasttrackstudio.app";
const shots = process.argv[2] ?? "/tmp/hub-live-shots";
await mkdir(shots, { recursive: true });
const wait = (ms) => new Promise((ok) => setTimeout(ok, ms));

async function tab(width, height, mobile) {
  const b = await browser();
  const evaluate = async (expression) => (await b.page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result.value;
  const until = async (e, ms = 30000) => { const end = Date.now() + ms; while (Date.now() < end) { try { if (await evaluate(`!!(${e})`)) return true; } catch {} await wait(200); } return false; };
  const click = (sel) => evaluate(`(() => { const e = document.querySelector(${JSON.stringify(sel)}); if (!e) return false; e.click(); return true; })()`);
  const type = async (sel, text) => { await evaluate(`document.querySelector(${JSON.stringify(sel)}).focus()`); await b.page("Input.insertText", { text }); };
  const choose = (sel, value) => evaluate(`(() => { const s = document.querySelector(${JSON.stringify(sel)}); s.value = ${JSON.stringify(value)}; s.dispatchEvent(new Event("change", { bubbles: true })); return s.value; })()`);
  const shot = async (n) => { const { data } = await b.page("Page.captureScreenshot", { format: "png" }); await writeFile(`${shots}/${n}.png`, Buffer.from(data, "base64")); };
  await b.page("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: mobile ? 3 : 1, mobile });
  return { ...b, evaluate, until, click, type, choose, shot };
}

const name = `FTS check ${new Date().toISOString().slice(11, 16)}`;
const o = await tab(1440, 900, false);
await o.page("Page.navigate", { url: `${origin}/demo` });
check("the demo opens on the real Drive", await o.until(`document.querySelector("[data-fts]")`, 60000));
await o.click(`[data-fts-place="home"]`);
check("Home lists the sets", await o.until(`document.querySelector("[data-fts-home]")`));
await o.click("[data-fts-new-set]");
await o.until(`document.querySelector("[data-fts-new-form] input[type=text]")`);
await o.type("[data-fts-new-form] input[type=text]", name);
await o.click(`[data-fts-new-form] button[type=submit]`);
check("a new set opens on its songs", await o.until(`document.querySelector("[data-fts-coordinate]") && document.body.innerText.includes(${JSON.stringify(name)})`));
const setPath = await o.evaluate("location.pathname");
console.log("set at", setPath);
for (const n of [0, 1]) {
  await o.click("[data-fts-add-song]");
  await o.until(`document.querySelectorAll("[data-fts-pick]").length > 2`);
  await o.evaluate(`document.querySelectorAll("[data-fts-pick]")[${n * 2}].click()`);
  await o.until(`document.querySelectorAll("[data-fts-coordinate] [data-fts-row]").length >= ${n + 1}`);
}
check("two songs added", await o.until(`document.querySelectorAll("[data-fts-coordinate] [data-fts-row]").length === 2`));
await o.type(`[data-fts-coordinate] input[placeholder="Key"]`, "G");
await o.evaluate(`document.querySelector('[data-fts-coordinate] input[placeholder="Key"]').dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }))`);
await o.evaluate(`document.activeElement.blur()`);
await wait(800);
await o.shot("live-songs");
await o.click(`[data-fts-tab="Lineup"]`);
await o.until(`document.querySelector("[data-fts-add-position]")`);
await o.choose(`[data-fts-add-position] select`, "bass");
await o.choose(`[data-fts-add-position] .fts-grow select`, "");
await o.until(`document.querySelector('[data-fts-add-position] input[placeholder="Name"]')`);
await o.type(`[data-fts-add-position] input[placeholder="Name"]`, "Test Bassist");
await o.click(`[data-fts-add-position] button[type=submit]`);
check("a player is on the lineup", await o.until(`document.querySelector("[data-fts-lineup]").innerText.includes("Test Bassist")`));
await o.shot("live-lineup");
await o.click(`[data-fts-tab="Send"]`);
await o.until(`document.querySelectorAll("[data-fts-send] [data-fts-link]").length >= 2`);
const who = await o.evaluate(`[...document.querySelectorAll("[data-fts-link]")].find((l) => l.innerText.includes("Test Bassist"))?.dataset.ftsLink`);
console.log("recipient", who);
// In the demo's sandbox Drive refuses links: Send says so and offers none.
const sandboxed = await o.evaluate(`document.querySelector('[data-fts-make="${who}"]')?.disabled === true && /In the demo no links are made/.test(document.body.innerText)`);
let made = false;
if (sandboxed) {
  check("in the demo, Send says a signed-in member makes links", true);
} else {
  await o.click(`[data-fts-make="${who}"]`);
  made = await o.until(`document.querySelector('[data-fts-link="${who}"] [data-fts-url]')`, 45000);
  check("Send made their link", made, await o.evaluate(`document.querySelector(".fts-said")?.innerText ?? ""`));
}
// What their link opens, on the real library: See theirs.
await o.click(`[data-fts-preview="${who}"]`);
check("See theirs opens their page", await o.until(`document.querySelector("[data-fts-mine] [data-fts-song]")`));
check("each song has a master rhythm chart to open", await o.until(`[...document.querySelectorAll("[data-fts-mine] [data-fts-song]")].every((s) => s.querySelector('[data-fts-chart="Master Rhythm"]:not([disabled])'))`), await o.evaluate(`document.querySelector("[data-fts-mine]").innerText.replace(/\n+/g, " / ").slice(0, 200)`));
await o.shot("live-preview-mine");
await o.click(`[data-fts-mine] [data-fts-chart]:not([disabled])`);
check("a real song's chart opens engraved in the set's key", await o.until(`[...document.querySelectorAll("[data-fts-sheet-page] svg")].some((s) => s.getBoundingClientRect().height > 300)`, 60000), await o.evaluate(`document.querySelector("[data-fts-sheet]")?.innerText.slice(0, 160) ?? ""`));
await o.shot("live-preview-sheet");
await o.click(`[data-fts-sheet] [data-fts-back]`);
await o.until(`document.querySelector("[data-fts-mine]")`);
await o.click(`[data-fts-mine] [data-fts-play]`);
check("Play opens a real song on Chart with its reference", await o.until(`document.querySelector("[data-fts-play-page] [data-home-chart] svg")`, 60000));
await new Promise((ok) => setTimeout(ok, 2500));
await o.shot("live-preview-play");
await o.click(`[data-fts-play-page] [data-fts-back]`);
await o.until(`document.querySelector("[data-fts-mine]")`);
let url = made ? await o.evaluate(`document.querySelector('[data-fts-link="${who}"] [data-fts-url]').dataset.ftsUrl`) : null;
url = url ?? process.env.HUB_LINK ?? null;
console.log("link", url);
await o.shot("live-send");
const openIn = await o.evaluate(`[...document.querySelectorAll("[data-fts-open]")].map((a) => a.href)`);
check("Open in names Session, Signal and Ignition with this set", openIn.length === 3 && openIn.every((h) => h.includes(setPath.split("/")[2])), openIn.join(" "));
// Saved on Drive: a reload finds the set and its songs.
await o.page("Page.navigate", { url: `${origin}/demo${setPath}` });
check("the set is on Drive after a reload", await o.until(`document.body.innerText.includes(${JSON.stringify(name)}) && document.querySelectorAll("[data-fts-row]").length === 2`, 60000));
console.log("organiser errors", o.errors.slice(0, 5));
await o.close();

if (url) {
  for (const [label, w, h, m] of [["desktop", 1440, 900, false], ["phone", 390, 844, true]]) {
    const p = await tab(w, h, m);
    await p.page("Page.navigate", { url });
    check(`${label}: the link opens the musician's page`, await p.until(`document.querySelector("[data-fts-mine]")`, 60000), await p.evaluate(`document.body.innerText.slice(0, 200)`));
    console.log(`${label} mine:`, (await p.evaluate(`document.querySelector("[data-fts-mine]")?.innerText ?? ""`)).replace(/\n+/g, " / ").slice(0, 300));
    check(`${label}: it says who it's for`, await p.evaluate(`/For \\S/.test(document.body.innerText)`));
    check(`${label}: no organiser's tabs or rail places`, await p.evaluate(`!document.querySelector("[data-fts-tab]") && !document.querySelector('[data-fts-place="people"]')`));
    await p.shot(`live-mine-${label}`);
    const charts = await p.evaluate(`document.querySelectorAll("[data-fts-mine] [data-fts-chart]:not([disabled])").length`);
    check(`${label}: charts to open`, charts > 0, `${charts}`);
    await p.click(`[data-fts-mine] [data-fts-chart]:not([disabled])`);
    const engraved = await p.until(`[...document.querySelectorAll("[data-fts-sheet-page] svg")].some((s) => s.getBoundingClientRect().height > 300)`, 60000);
    check(`${label}: a chart opens engraved`, engraved, await p.evaluate(`document.querySelector("[data-fts-sheet]")?.innerText.slice(0, 200) ?? ""`));
    await p.shot(`live-sheet-${label}`);
    await p.click(`[data-fts-sheet] [data-fts-back]`);
    await p.until(`document.querySelector("[data-fts-mine]")`);
    await p.click(`[data-fts-mine] [data-fts-play]`);
    check(`${label}: Play opens the song on Chart`, await p.until(`document.querySelector("[data-fts-play-page] [data-home-chart] svg")`, 60000));
    await wait(2500);
    await p.shot(`live-play-${label}`);
    console.log(`${label} errors`, p.errors.slice(0, 5));
    await p.close();
  }
}

const failed = results.filter((r) => !r.passed).length;
console.log(`${results.length - failed}/${results.length} passed; shots in ${shots}`);
process.exit(failed ? 1 : 0);
