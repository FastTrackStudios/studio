// The charts Keyflow's landing page types, engraved at every letter by the
// app's own engraver (features/music/notation/notation-view/examples/landing_frames.rs).
export interface Chart {
  text: string;
  /** The line being typed after each letter, highlighted. */
  lines: string[];
  /** After each letter: how many pieces of the last page stay at its start and
   * at its end, and those between. Null: the text doesn't read just then. */
  frames: (number[] | null)[];
}
export interface Film {
  area: [number, number, number, number];
  pieces: string[];
  charts: Chart[];
}

/** The pieces on the page after each letter; a text that doesn't read holds the page before it. */
export function pages(chart: Chart): number[][] {
  let last: number[] = [];
  return chart.frames.map((frame) => {
    if (frame) {
      const [start, end, ...between] = frame;
      last = [...last.slice(0, start), ...between, ...last.slice(last.length - end)];
    }
    return last;
  });
}

/** The page shown at a letter while the text is taken away: one that doesn't
 * read holds the page before it, which is the longer text's. */
export function backwards(chart: Chart, whole: number[][]): number[][] {
  const held = [...whole];
  for (let at = held.length - 2; at >= 0; at--)
    if (!chart.frames[at]) held[at] = held[at + 1];
  return held;
}

/** The text typed so far, highlighted. The frames hold only the line being typed. */
export function source(chart: Chart, letters: number): string {
  const lines: string[] = [];
  for (let at = 0; at <= letters; at++)
    if (at === letters || chart.text[at] === "\n") lines.push(chart.lines[at]);
  return lines.join("\n");
}

/** The window's name: the title as it is typed so far. */
export function filename(text: string): string {
  return (text.split("\n", 1)[0].trim().replaceAll(" ", "_") || "chart") + ".kf";
}
