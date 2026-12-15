import { test, expect } from "bun:test";
import { apps, home, domain } from "./products";
import { page } from "./page";
import { existsSync } from "node:fs";

for (const id of ["studio", ...apps] as const) {
  test(
    id + " has a single heading, real local assets, and an app launch link",
    () => {
      const html = page(id);
      expect(html.match(/<h1>/g)).toHaveLength(1);
      expect(html).toContain('href="' + home(id) + '/home"');
      for (const [, path] of html.matchAll(
        /(?:href|src|content)="(?:https:\/\/fasttrackstudio.app)?(\/_site\/[^"]+)"/g,
      )) {
        if (path !== "/_site/site.js")
          expect(existsSync("public" + path), path).toBe(true);
      }
      for (const [, target] of html.matchAll(/href="#([^"]+)"/g))
        expect(html).toContain('id="' + target + '"');
    },
  );
}
for (const id of apps)
  test(
    id + " standalone links back to the catalog and preserves app paths",
    () => {
      const html = page(id, true);
      for (const app of apps)
        expect(html).toContain('href="' + domain + "/" + app + '"');
      expect(html).toContain('rel="canonical" href="' + home(id) + '/"');
    },
  );
