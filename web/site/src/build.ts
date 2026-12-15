import { cpSync, rmSync } from "node:fs";
import { page } from "./page";
import { domain } from "./products";

const script = await Bun.build({
  entrypoints: ["src/client.ts"],
  minify: true,
});
if (!script.success) throw new AggregateError(script.logs);
rmSync("dist", { recursive: true, force: true });
const sitemap = (urls: string[]) =>
  `<?xml version="1.0" encoding="UTF-8"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">${urls.map((url) => `<url><loc>${url}</loc></url>`).join("")}</urlset>`;
const root = "dist/studio";
cpSync("public", root, { recursive: true });
await Bun.write(root + "/_site/site.js", script.outputs[0]);
await Bun.write(root + "/index.html", page("studio"));
await Bun.write(root + "/sitemap.xml", sitemap([domain + "/"]));
await Bun.write(
  root + "/robots.txt",
  `User-agent: *\nAllow: /\nSitemap: ${domain}/sitemap.xml\n`,
);
