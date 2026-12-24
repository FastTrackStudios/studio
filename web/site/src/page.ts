import { forward } from "./forward";
import {
  apps,
  domain,
  home,
  products,
  repository,
  words,
  type App,
  type Page,
} from "./products";

const charts = "https://keyflow.fasttrackstudio.app/";
const arrow = '<span aria-hidden="true">↗</span>';
const mark =
  '<img width="36" height="36" src="/_site/studio.svg" alt="">FastTrackStudio';
const icon = (id: App) =>
  `<img width="42" height="42" alt="" src="/_site/${id}.png">`;
const shot = (src: string, alt: string, cls = "", lazy = false) =>
  `<img class="${cls}" alt="${alt}" src="/_site/${src}.webp" ${lazy ? 'loading="lazy"' : 'fetchpriority="high"'}>`;

function screens(id: App, own = false) {
  const app = { ...products[id], ...(own && products[id].own) };
  return `<div class="devices">${shot(app.screen, app.alt, "desktop")}${shot(app.phone, app.name + " on a phone", "phone")}</div>`;
}

function preview() {
  return `<div class="showcase"><div id="preview">${screens("session")}</div>
<div class="picker" role="group" aria-label="Preview an app">${apps
    .map((id) => {
      const app = products[id];
      return `<button aria-controls="preview" aria-pressed="${id === "session"}" data-desktop="${app.screen}" data-alt="${app.alt}" data-phone="${app.phone}" style="--accent:${app.color}">${app.name}</button>`;
    })
    .join("")}</div></div>`;
}

function family(own = false) {
  const keyflow = `<div class="thumb"><img src="/_site/score.svg" alt="A music chart with chord symbols above the staff" loading="lazy"></div>
      <h3><img width="42" height="42" alt="" src="/_site/keyflow.svg">Keyflow${own ? ` ${arrow}` : ""}</h3>
      <p>Sheet music and charting</p>`;
  return `<section id="apps" class="wrap section">
<p class="eyebrow">The apps</p><h2>Tools for the studio and stage.</h2>
<div class="family">${apps
    .map((id) => {
      const app = { ...products[id], ...(own && products[id].own) };
      return `<a href="${home(id)}/" style="--accent:${app.color}"><div class="thumb">${shot(app.screen, app.alt, "", true)}</div><h3>${icon(id)}${app.name} ${arrow}</h3><p>${app.category}</p></a>`;
    })
    .join("")}
    ${
      own
        ? `<a href="${charts}" style="--accent:#b586ff">${keyflow}</a>`
        : `<article id="keyflow" style="--accent:#b586ff">
      ${keyflow}
      <small>In development</small>
    </article>`
    }</div></section>`;
}

function features(id: App) {
  const app = products[id];
  return `<section id="features" class="wrap section features"><div><p class="eyebrow">Inside ${app.name}</p><h2>${{ session: "Studio edits and live sets.", signal: "Studio tones, live switches.", ignition: "Lighting design and live control." }[id]}</h2>
 ${app.features.map(([title, copy, src], i) => `<details name="feature" ${i === 0 ? "open" : ""}><summary>${title}</summary><p>${copy}</p><div class="detail">${shot(src, title + " in " + app.name, "", true)}</div></details>`).join("")}
 </div></section>`;
}

function mix() {
  return `<section class="wrap section demo"><div><p class="eyebrow">In the studio</p><h2>Build the mix.</h2><p>Arrange the tracks in Session, then shape the guitar tone with Signal. Automate the level so the guitar sits under the vocal in the verse and comes forward for the solo.</p>
  <div class="actions"><a href="${home("session")}/">Open Session ${arrow}</a><a href="${home("signal")}/">Open Signal ${arrow}</a></div></div>
  ${shot("mixer", "Color-coded channels, faders, and pan controls in the Session mixer", "mix-screen", true)}</section>`;
}

function song() {
  const sections = [
    ["Intro", "Clean", "Blue wash"],
    ["Verse", "Shimmer", "Side light"],
    ["Chorus", "Drive", "Full stage"],
    ["Bridge", "Delay", "Spotlight"],
    ["Outro", "Clean", "Fade out"],
  ];
  return `<section class="wrap section demo" id="features"><div><p class="eyebrow">On stage</p><h2>Run the show.</h2><p>Session sets the tempo. Signal changes your guitar sound and Ignition brings up the next look. Choose a section to see how the cues line up.</p></div>
 <div class="score"><div class="track"><strong>Example arrangement</strong><span>4/4 · 120 BPM</span></div>
 <div class="cues">${sections.map(([name, patch, light], i) => `<button type="button" aria-pressed="${i === 2}" data-patch="${patch}" data-light="${light}">${name}</button>`).join("")}</div>
 <div aria-live="polite">${apps.map((id, i) => `<div class="track" style="--accent:${products[id].color}">${icon(id)}${products[id].name}<strong data-value>${sections[2][i]}</strong></div>`).join("")}</div></div></section>`;
}

/** The apex's page, or an app's: `/` of its own domain, the app itself at /home. */
export function page(id: Page) {
  const app = id === "studio" ? null : products[id];
  const base = app ? domain : "";
  const name = app?.name ?? "FastTrackStudio";
  const headline = app?.headline ?? ["In the studio.", "On stage."];
  const description =
    app?.intro ??
    "Edit and mix multitracks in the studio. Take the same arrangement on stage to run backing tracks, guitar patches, and lights in sync.";
  const title = app
    ? name + " — " + app.category + " | FastTrackStudio"
    : "FastTrackStudio — Studio production and live performance software";
  const url = home(id) + "/";
  const launch = `${home(id)}/home`;
  const open = `<a class="button" href="${launch}">Open ${app?.name ?? "Studio"} ${arrow}</a>`;
  return `<!doctype html><html lang="en" data-type="software" style="--accent:${app?.color ?? "#89c6ff"}">
 <head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>${title}</title>${app ? forward("/home", words) : ""}
 <meta name="description" content="${description}"><meta name="theme-color" content="#090a0c">
 <meta property="og:title" content="${title}"><meta property="og:description" content="${description}"><meta property="og:type" content="website"><meta property="og:url" content="${url}"><meta property="og:image" content="${home(id)}/_site/${id}-share.jpg"><meta name="twitter:card" content="summary_large_image">
 <link rel="canonical" href="${url}"><link rel="icon" href="/_site/${app ? id + ".png" : "studio.svg"}"><link rel="stylesheet" href="/_site/site.css">
 <script src="/_site/site.js" defer></script></head>
 <body class="${id}"><a class="skip" href="#main">Skip to content</a>
 <header class="wrap"><a class="brand" href="${base}/">${mark}</a>
 <button class="menu" aria-expanded="false" aria-controls="links">Menu</button>
 <nav id="links" aria-label="Main">${apps.map((key) => `<a ${key === id ? 'aria-current="page"' : ""} href="${home(key)}/">${products[key].name}</a>`).join("")}<a href="${app ? charts : "#keyflow"}">Keyflow</a><a href="#downloads">Downloads</a></nav>
 <a class="github" href="${repository}">GitHub ${arrow}</a></header>
 <main id="main"><section class="hero wrap" data-enter><div class="intro"><p class="tag">${app ? `${icon(id as App)}${name}` : "Music software"}</p>
 <h1>${headline[0]}<br><em>${headline[1]}</em></h1><p class="lead">${description}</p>
 <div class="actions">${open}<a href="${app ? "#features" : "#apps"}">${app ? "See features" : "Explore apps"} <span aria-hidden="true">↓</span></a></div></div>
 <div class="visual">${id === "studio" ? preview() : screens(id, true)}</div></section>
 ${app ? features(id as App) : mix() + song() + family()}
 ${app ? family(true) : ""}
 <section id="downloads" class="wrap section download"><div><p class="eyebrow">Downloads</p><h2>Get ${name}.</h2><p>Open the web app or check the Studio releases for available desktop builds.</p></div><div class="actions">${open}<a href="${repository}/releases">View releases ${arrow}</a></div></section>
 </main><footer class="wrap"><a class="brand" href="${base}/">${mark}</a>${app ? "" : `<a href="https://codywright.info">Cody Wright ${arrow}</a>`}<a href="${repository}">GitHub ${arrow}</a></footer></body></html>`;
}
