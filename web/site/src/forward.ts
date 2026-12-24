/** An old `/` address the app reads goes on to the app, its query and fragment
 * kept; anything else stays on the landing page. The first script of the page,
 * so nothing of the landing shows before it. */
export const forward = (app: string, words: string[]) =>
  `<script>for (const part of [location.search, location.hash]) if (${JSON.stringify(words)}.some((word) => new URLSearchParams(part.slice(1)).has(word))) { location.replace(${JSON.stringify(app)} + location.search + location.hash); break; }</script>`;
