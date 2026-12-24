// One domain's page as built, on this machine: `SITE=keyflow bun run dev` (the apex unless said).
// Watched: a change to a source builds it again.
import "./build";

const root = "dist/" + (process.env.SITE ?? "studio");
const server = Bun.serve({
  hostname: "127.0.0.1",
  port: Number(process.env.PORT ?? 3002),
  async fetch(req) {
    const path = new URL(req.url).pathname;
    const name = path === "/" ? "/index.html" : path;
    const file = Bun.file(root + name);
    if (/^\/[\w./-]+$/.test(name) && !name.includes("..") && (await file.exists()))
      return new Response(file);
    return new Response("Not found", { status: 404 });
  },
});
console.log(server.url.href);
