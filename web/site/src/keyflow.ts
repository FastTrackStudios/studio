// Keyflow's landing page, as the site it had before (FastTrackStudios/keyflow,
// apps/web/src/routes/home.rs): static, its chart played back from frames.
import { filename, pages, source, type Film } from "./keyflow-frames";
import { forward } from "./forward";

const home = "https://keyflow.fasttrackstudio.app";
const editor = "/editor";
const guide = "https://github.com/FastTrackStudios/keyflow/tree/main/docs/guides";
const repository = "https://github.com/FastTrackStudios/studio";
const title = "Keyflow: chart writing, accelerated";
const description =
  "Type a chart as simple text and watch it engraved as you go. Text, DAW sessions and charts convert to each other. No account required.";

const head = (id: string) =>
  `<marker id="kf-head-${id}" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="5" markerHeight="5" orient="auto-start-reverse"><path class="kf-flow-head-${id}" d="M0,0 L10,5 L0,10 Z"/></marker>`;
const edge = (id: string, x1: number, y1: number, x2: number, y2: number) =>
  `<line class="kf-flow-edge kf-flow-edge-${id}" x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" marker-start="url(#kf-head-${id})" marker-end="url(#kf-head-${id})"/>`;

export function keyflow(film: Film): string {
  const first = film.charts[0];
  const letters = first.text.length;
  const page = pages(first)[letters];
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${title}</title>
${forward(editor, ["fixture"])}
<meta name="description" content="${description}">
<meta name="theme-color" content="#0d0e10">
<meta property="og:title" content="${title}"><meta property="og:description" content="${description}"><meta property="og:type" content="website"><meta property="og:url" content="${home}/"><meta property="og:image" content="${home}/_site/keyflow-share.jpg"><meta name="twitter:card" content="summary_large_image">
<link rel="canonical" href="${home}/">
<link rel="icon" href="/_site/keyflow.svg">
<link rel="manifest" href="/manifest.webmanifest">
<link rel="apple-touch-icon" href="/icon-192.png">
<link rel="preload" href="/_site/Geist-latin.woff2" as="font" type="font/woff2" crossorigin>
<link rel="stylesheet" href="/_site/site.css">
<script src="/_site/site.js" defer></script>
</head>
<body>
<div class="kf-shell">
<div class="kf-alpha-banner">Keyflow is in Early Alpha, many things are currently broken but are being worked on.</div>
<header class="kf-header">
<a class="kf-wordmark" href="/"><img class="kf-wordmark-icon" src="/_site/keyflow.svg" alt=""><span>Keyflow</span></a>
<nav class="kf-nav" aria-label="Main"><a href="${editor}">Editor</a><a href="${guide}">Guide</a><a href="${repository}">Source</a></nav>
</header>
<main class="kf-main">
<section class="kf-hero">
<div class="kf-hero-copy">
<h1 class="kf-display">Chart Writing, <span class="kf-accel">Accelerated</span></h1>
<div class="kf-flow"><svg class="kf-flow-svg" viewBox="0 0 340 184" role="img" aria-label="Simple text and a DAW session each convert to a chart, and to each other. Every arrow points both ways.">
<defs>${head("strong")}${head("soft")}</defs>
${edge("strong", 74.7, 141.5, 157.5, 37.6)}${edge("strong", 265.3, 141.5, 182.5, 37.6)}${edge("soft", 100, 165, 240, 165)}
<text class="kf-flow-node kf-flow-node-out" x="170" y="26" text-anchor="middle">Beautiful Chart</text>
<text class="kf-flow-node" x="56" y="170" text-anchor="middle">Simple Text</text>
<text class="kf-flow-node" x="284" y="170" text-anchor="middle">DAW Session</text>
</svg></div>
<div class="kf-cta"><a class="kf-button kf-button-primary" href="${editor}#new" data-open>Open the editor</a><a class="kf-button" href="${guide}">Read the guide</a></div>
<p class="kf-note">No Account Required</p>
</div>
<div class="kf-window" role="img" aria-label="A chart typed as text on one side, engraved as a page on the other.">
<div class="kf-window-bar"><span class="kf-window-name" data-name>${filename(first.text)}</span><span class="kf-window-tag">engraved by Keyflow</span></div>
<div class="kf-window-body">
<pre class="kf-source" data-source>${source(first, letters)}</pre>
<div class="kf-chart"><svg data-sheet xmlns="http://www.w3.org/2000/svg" viewBox="${film.area.join(" ")}">${page.map((piece) => film.pieces[piece].trim()).join("")}</svg></div>
</div>
</div>
</section>
</main>
</div>
</body>
</html>
`;
}
