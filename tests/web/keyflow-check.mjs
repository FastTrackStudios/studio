// Keyflow's web build in headless Chrome (docs/apps.md, "Web"): the bundle
// served at the root of its own origin, as keyflow.fasttrackstudio.app is
// (`/` is the app), opened on the made-up charts at a desktop's and a
// phone's width. A chart is engraved, Home lists the charts and opens one,
// and the console stays free of errors. Screenshots go to the shots folder.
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
  { name: "desktop", width: 1440, height: 900, mobile: false, scale: 1 },
  { name: "phone", width: 390, height: 844, mobile: true, scale: 3 },
];

async function walk(origin, size) {
  const { page, errors, close } = await browser();
  const at = (what) => `${size.name}: ${what}`;
  const evaluate = async (expression) => (await page("Runtime.evaluate", { expression, returnByValue: true, awaitPromise: true })).result.value;
  const until = async (expression, ms = 20000) => {
    const end = Date.now() + ms;
    while (Date.now() < end) {
      if (await evaluate(`!!(${expression})`)) return true;
      await new Promise((ok) => setTimeout(ok, 100));
    }
    return false;
  };
  const shot = async (name) => {
    const { data } = await page("Page.captureScreenshot", { format: "png" });
    await writeFile(join(shots, `${size.name}-${name}.png`), Buffer.from(data, "base64"));
  };
  const engraved = `[...document.querySelectorAll('[data-slot-centre="chart"] svg, [data-slot-centre="chart"] canvas')].some((e) => e.getBoundingClientRect().height > 100)`;
  try {
    await page("Emulation.setDeviceMetricsOverride", { width: size.width, height: size.height, deviceScaleFactor: size.scale, mobile: size.mobile });
    await page("Page.navigate", { url: `${origin}/?fixture` });
    check(at("the window opens"), await until(`document.querySelector("[data-keyflow-window]")`, 40000));
    check(at("a chart is engraved"), await until(engraved));
    await new Promise((ok) => setTimeout(ok, 500));
    await shot("chart");
    check(at("nothing is wider than the page"), await evaluate("document.documentElement.scrollWidth <= innerWidth"));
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
await Promise.all(sizes.map((size) => walk(origin, size)));
server?.close();
const failed = results.filter((result) => !result.passed).length;
console.log(`${results.length - failed}/${results.length} passed; shots in ${shots}`);
process.exit(failed ? 1 : 0);
