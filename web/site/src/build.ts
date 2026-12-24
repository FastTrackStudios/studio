import { cpSync, existsSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { brotliCompressSync, gunzipSync, gzipSync } from "node:zlib";
import { join } from "node:path";
import { keyflow } from "./keyflow";
import { page } from "./page";
import { apps, domain, home } from "./products";

// `bun src/build.ts [out]`: one folder per domain, `dist/` unless said.
const dist = process.argv[2] ?? "dist";
rmSync(dist, { recursive: true, force: true });

async function script(entry: string) {
  const built = await Bun.build({ entrypoints: [entry], minify: true });
  if (!built.success) throw new AggregateError(built.logs);
  return built.outputs[0];
}
async function about(root: string, home: string) {
  await Bun.write(
    root + "/sitemap.xml",
    `<?xml version="1.0" encoding="UTF-8"?><urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"><url><loc>${home}/</loc></url></urlset>`,
  );
  await Bun.write(
    root + "/robots.txt",
    `User-agent: *\nAllow: /\nSitemap: ${home}/sitemap.xml\n`,
  );
}
/** The server sends a file's .br or .gz when it is there: it compresses nothing itself. */
function compress(root: string) {
  for (const file of readdirSync(root, { recursive: true }) as string[]) {
    if (!/\.(html|css|js|json|svg)$/.test(file)) continue;
    const body = readFileSync(join(root, file));
    writeFileSync(join(root, file + ".br"), brotliCompressSync(body));
    writeFileSync(join(root, file + ".gz"), gzipSync(body, { level: 9 }));
  }
}

const studio = join(dist, "studio");
cpSync("public", studio, { recursive: true });
await Bun.write(studio + "/_site/site.js", await script("src/client.ts"));
await Bun.write(studio + "/index.html", page("studio"));
await about(studio, domain);

// Each app's: its page, and of the files only those it names.
for (const id of apps) {
  const root = join(dist, id);
  const html = page(id);
  await Bun.write(root + "/index.html", html);
  await Bun.write(root + "/_site/site.js", await script("src/client.ts"));
  const named = [...html.matchAll(/\/_site\/([\w.-]+)/g)].map(([, file]) => file);
  for (const file of new Set([...named, ...readdirSync("public/_site").filter((file) => /woff2$|^LICENSE/.test(file))]))
    if (file !== "site.js")
      cpSync([`apps/${file}`, `public/_site/${file}`].find(existsSync) ?? file, `${root}/_site/${file}`);
  await about(root, home(id));
  compress(root);
}

const flow = join(dist, "keyflow");
const frames = gunzipSync(readFileSync("keyflow/frames.json.gz"));
cpSync("keyflow/files", flow + "/_site", { recursive: true });
cpSync("keyflow/site.css", flow + "/_site/site.css");
cpSync("public/_site/keyflow.svg", flow + "/_site/keyflow.svg");
await Bun.write(flow + "/_site/site.js", await script("src/keyflow-client.ts"));
await Bun.write(flow + "/_site/frames.json", frames);
await Bun.write(flow + "/index.html", keyflow(JSON.parse(frames.toString())));
await about(flow, "https://keyflow.fasttrackstudio.app");
compress(flow);
