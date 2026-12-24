// The pictures of Ignition and Signal on their landing pages (web/site/apps),
// taken of the web builds as they are, on the made-up library: run again when
// an app's look has changed.
//
//   node tests/web/landing-shots.mjs <dx folder: target/dx> [out dir]
//   node tests/web/landing-shots.mjs 'https://{app}.fasttrackstudio.app' [out dir]: of the apps as deployed
//   ONLY=ignition-busk,signal-patch: those pictures alone.

import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { browser, serve } from "./hub-check.mjs";

const [, , dx, out = fileURLToPath(new URL("../../web/site/apps", import.meta.url))] = process.argv;
if (!dx) {
  console.error("usage: node tests/web/landing-shots.mjs <target/dx> [out dir]");
  process.exit(2);
}
const wait = (ms) => new Promise((ok) => setTimeout(ok, ms));
// WebGPU on SwiftShader's Vulkan, for Ignition's stage.
const flags = ["--enable-unsafe-webgpu", "--enable-features=Vulkan", "--use-vulkan=swiftshader", "--enable-unsafe-swiftshader"];
const desktop = { width: 1440, height: 900 }, phone = { width: 390, height: 844, mobile: true };
const drawn = `document.getElementById("ignition-stage-frame")?.contentDocument?.getElementById("ignition-stage-host")?.dataset.stage === "drawn"`;
// What says where the picture was taken, not what the app does.
const tidy = `[document, ...[...document.querySelectorAll("iframe")].map((f) => f.contentDocument).filter(Boolean)].map((page) => { const at = page.createTreeWalker(page.body, NodeFilter.SHOW_TEXT); const found = []; while (at.nextNode()) if (/made-up library|\\u00b7 the song's show|^Room /.test(at.currentNode.textContent)) found.push(at.currentNode.parentElement); found.forEach((e) => (e.style.visibility = "hidden")); return found.length; }).join()`;

async function take(app, size, ready, all) {
  const only = process.env.ONLY?.split(","), shots = all.filter(([name]) => !only || only.includes(name));
  if (!shots.length) return;
  const server = dx.startsWith("http") ? null : await serve(join(dx, app, "release/web/public"));
  const origin = server ? `http://127.0.0.1:${server.address().port}` : dx.replace("{app}", app);
  const { page, close } = await browser(flags);
  const js = async (expression) => (await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result.value;
  try {
    await page("Emulation.setDeviceMetricsOverride", { ...size, mobile: !!size.mobile, deviceScaleFactor: size.mobile ? 2 : 1 });
    await page("Page.navigate", { url: `${origin}/home?fixture` });
    const until = async (what, ms) => { for (const end = Date.now() + ms; Date.now() < end; await wait(200)) if (await js(`!!(${what})`)) return; throw new Error(`${app}: never ${what}`); };
    await until(ready, 60000);
    for (const [name, before, clip] of shots) {
      for (const press of [before ?? []].flat()) {
        await js(press);
        await wait(700);
      }
      await wait(2500);
      await js(tidy);
      await wait(200);
      // The stage's lights come and go: the fullest of a few pictures.
      let data = "";
      for (const end = Date.now() + (app === "ignition" ? 30000 : 0); !data || Date.now() < end; ) {
        const next = (await page("Page.captureScreenshot", { format: "webp", quality: 82, ...(clip && { clip: { ...clip, scale: 1 } }) })).data;
        if (next.length > data.length) data = next;
        await wait(500);
      }
      await writeFile(join(out, `${name}.webp`), Buffer.from(data, "base64"));
      console.log(`${name}.webp`);
    }
  } finally {
    await close();
    server?.closeAllConnections();
    server?.close();
  }
}

const go = (selector) => `document.querySelector(${JSON.stringify(selector)})?.click()`;
await mkdir(out, { recursive: true });
await Promise.all([
  take("ignition", desktop, drawn, [["ignition-busk", null], ["ignition-song", go("[data-page=show]"), { x: 477, y: 75, width: 963, height: 640 }]]),
  take("ignition", phone, drawn, [["ignition-busk-phone", null]]),
  // Signal's rig itself shows pedals and amps by their makers' names: not on a public page.
  take("signal", desktop, `document.querySelector("[data-signal-load]")`, [["signal-patch", go("[data-foot=build]")], ["signal-browser", [go("[data-foot=perform]"), go("[data-foot=browser]")]]]),
  take("signal", phone, `document.querySelector("[data-signal-to=Switches]")`, [["signal-switches-phone", go("[data-signal-to=Switches]")]]),
  take("signal", { ...phone, height: 600 }, `document.querySelector("[data-signal-to=Macros]")`, [["signal-macros-phone", go("[data-signal-to=Macros]")]]),
]);
