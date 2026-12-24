import { expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { keyflow } from "./keyflow";
import { backwards, filename, pages, source, type Film } from "./keyflow-frames";

const film: Film = JSON.parse(
  gunzipSync(readFileSync("keyflow/frames.json.gz")).toString(),
);
const plain = (html: string) =>
  html
    .replace(/<[^>]*>/g, "")
    .replaceAll("&lt;", "<")
    .replaceAll("&gt;", ">")
    .replaceAll("&quot;", '"')
    .replaceAll("&#39;", "'")
    .replaceAll("&amp;", "&");

test("Keyflow's page is static, with local files that exist and the app at /editor", () => {
  const html = keyflow(film);
  expect(html.match(/<h1/g)).toHaveLength(1);
  expect(html.match(/href="\/editor"/g)).toHaveLength(1);
  expect(html.match(/href="\/editor#new" data-open/g)).toHaveLength(1);
  expect(html).not.toMatch(/\/assets\/|\/wasm\/|\.wasm|config\.json/);
  for (const [, file] of html.matchAll(/(?:href|src)="\/_site\/([^"]+)"/g))
    if (file !== "site.js")
      expect(
        [`keyflow/files/${file}`, `keyflow/${file}`, `public/_site/${file}`].some(existsSync),
        file,
      ).toBe(true);
  expect(existsSync("keyflow/files/keyflow-share.jpg")).toBe(true);
});

test("an old address goes on to the app only with a word it reads, all of it kept", () => {
  const script = keyflow(film).match(/<script>(.*?)<\/script>/)![1];
  const from = (search: string, hash: string) => {
    let to = "";
    new Function("location", script)({ search, hash, replace: (url: string) => (to = url) });
    return to;
  };
  expect(from("", "")).toBe("");
  expect(from("?utm_source=fixture", "#top")).toBe("");
  expect(from("?a=1&fixture", "#x")).toBe("/editor?a=1&fixture#x");
  expect(from("", "#fixture")).toBe("/editor#fixture");
});

test("every letter of every chart has its text and a page that is in the film", () => {
  for (const chart of film.charts) {
    const typed = pages(chart);
    const taken = backwards(chart, typed);
    expect(typed).toHaveLength(chart.text.length + 1);
    for (let at = 0; at <= chart.text.length; at++) {
      expect(plain(source(chart, at))).toBe(chart.text.slice(0, at));
      for (const piece of [...typed[at], ...taken[at]]) expect(film.pieces[piece]).toBeDefined();
    }
    expect(typed.at(-1)!.length).toBeGreaterThan(50);
  }
});

test("a text that doesn't read holds the page before it, either way", () => {
  const chart = { text: "abc", lines: [], frames: [null, [0, 0, 5, 6], null, [1, 0, 7]] };
  expect(pages(chart)).toEqual([[], [5, 6], [5, 6], [5, 7]]);
  expect(backwards(chart, pages(chart))).toEqual([[5, 6], [5, 6], [5, 7], [5, 7]]);
});

test("the window is named after the title typed so far", () => {
  expect(filename("")).toBe("chart.kf");
  expect(filename("Midnight Dreams\n72bpm")).toBe("Midnight_Dreams.kf");
});
