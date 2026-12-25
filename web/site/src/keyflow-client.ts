// The chart that types itself: the engraved frames played back, forever.
import { backwards, filename, pages, source, type Film } from "./keyflow-frames";

const TYPE = 38;
const DELETE = 12;
const HOLD = 3800;
const BLANK = 400;

const text = document.querySelector<HTMLElement>("[data-source]")!;
const name = document.querySelector<HTMLElement>("[data-name]")!;
const sheet = document.querySelector<SVGSVGElement>("[data-sheet]")!;
const sleep = (ms: number) => new Promise((done) => setTimeout(done, ms));

async function play() {
  const answer = await fetch("/_site/frames.json");
  if (!answer.ok) return;
  const film: Film = await answer.json();
  const typed = film.charts.map(pages);
  const taken = film.charts.map((chart, at) => backwards(chart, typed[at]));

  // Each piece is one element; only what changed between two letters is touched.
  const made = film.pieces.map<Element | null>(() => null);
  const element = (piece: number) => {
    made[piece] ??= new DOMParser().parseFromString(
      `<svg xmlns="http://www.w3.org/2000/svg">${film.pieces[piece]}</svg>`,
      "image/svg+xml",
    ).documentElement.firstElementChild!;
    return document.importNode(made[piece]!, true);
  };
  let shown: number[] | null = null;
  const draw = (page: number[]) => {
    if (page === shown) return;
    if (!shown) sheet.replaceChildren();
    const was = shown ?? [];
    let start = 0;
    while (start < was.length && start < page.length && was[start] === page[start]) start++;
    let end = 0;
    while (
      end < was.length - start &&
      end < page.length - start &&
      was[was.length - 1 - end] === page[page.length - 1 - end]
    )
      end++;
    for (let gone = was.length - start - end; gone > 0; gone--) sheet.children[start].remove();
    const after = sheet.children[start] ?? null;
    for (const piece of page.slice(start, page.length - end)) sheet.insertBefore(element(piece), after);
    shown = page;
  };
  const show = (chart: number, letters: number, page: number[]) => {
    text.innerHTML = source(film.charts[chart], letters);
    name.textContent = filename(film.charts[chart].text.slice(0, letters));
    draw(page);
  };

  for (let at = 0; ; ) {
    await sleep(HOLD);
    for (let letters = film.charts[at].text.length - 1; letters >= 0; letters--) {
      show(at, letters, taken[at][letters]);
      await sleep(DELETE);
    }
    at = (at + 1) % film.charts.length;
    await sleep(BLANK);
    for (let letters = 1; letters <= film.charts[at].text.length; letters++) {
      // Nothing of a new chart reads yet: the page stays as the last one left it.
      const page = typed[at][letters];
      show(at, letters, page.length ? page : (shown ?? []));
      await sleep(TYPE);
    }
  }
}

if (!matchMedia("(prefers-reduced-motion: reduce)").matches) void play();
