import { test, expect } from "bun:test";
import { apps, home } from "./products";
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
        /(?:href|src|content)="(?:https:\/\/(?:\w+\.)?fasttrackstudio.app)?(\/_site\/[^"]+)"/g,
      )) {
        if (path !== "/_site/site.js")
          expect(
            existsSync("public" + path) || existsSync(path.replace("/_site", "apps")),
            path,
          ).toBe(true);
      }
      for (const [, target] of html.matchAll(/href="#([^"]+)"/g))
        expect(html).toContain('id="' + target + '"');
    },
  );
}
for (const id of apps)
  test(id + " has a page of its own, linked to the other apps' domains", () => {
    const html = page(id);
    for (const app of apps) expect(html).toContain(`href="${home(app)}/"`);
    expect(html).toContain('href="https://keyflow.fasttrackstudio.app/"');
    expect(html).toContain(`rel="canonical" href="${home(id)}/"`);
    // Static: nothing of the app is asked for, and an old address goes on to it.
    expect(html).not.toMatch(/\/assets\/|\.wasm|config\.json/);
    expect(html).toContain('"setlist"');
    expect(html).toContain('location.replace("/home"');
    expect(html).not.toContain("In development");
    expect(html).not.toContain("codywright");
  });

test("the catalog opens the apps and previews Keyflow without a launch link", () => {
  const html = page("studio");
  for (const app of apps) {
    expect(html).toContain(`href="${home(app)}/"`);
    expect(html).not.toContain(`href="/${app}"`);
  }
  expect(html).toContain('id="keyflow"');
  expect(html).toContain("Sheet music and charting");
  expect(html).not.toContain("keyflow.fasttrackstudio.app");
});
