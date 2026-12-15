import { page } from "./page";
import { apps, home } from "./products";
const server = Bun.serve({
  hostname: "127.0.0.1",
  port: Number(process.env.PORT ?? 3002),
  async fetch(req) {
    const path = new URL(req.url).pathname;
    const app = apps.find((id) => path === "/" + id || path === "/" + id + "/");
    if (app) return Response.redirect(home(app) + "/" + new URL(req.url).search, 302);
    if (path === "/")
      return new Response(page("studio"), {
        headers: { "Content-Type": "text/html;charset=utf-8" },
      });
    if (path === "/_site/site.js") {
      const result = await Bun.build({ entrypoints: ["src/client.ts"] });
      return new Response(result.outputs[0], {
        headers: { "Content-Type": "text/javascript" },
      });
    }
    if (/^\/_site\/[\w.-]+$/.test(path)) {
      const file = Bun.file("public" + path);
      if (await file.exists()) return new Response(file);
    }
    return new Response("Not found", { status: 404 });
  },
});
console.log(server.url.href);
