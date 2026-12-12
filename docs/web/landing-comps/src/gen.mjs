import fs from 'node:fs';
import vm from 'node:vm';

const OUT = process.argv[2];
const logicSrc = fs.readFileSync(new URL('./release-logic.js', import.meta.url), 'utf8');
const ctx = {};
vm.createContext(ctx);
vm.runInContext(logicSrc + ';this.FTS=FTS;this.ftsCell=ftsCell;this.ftsMB=ftsMB;', ctx);
const { FTS, ftsCell, ftsMB } = ctx;

// ---------- the family ----------
// The dark neutrals and the accents are the apps' own (features/places/launcher/launcher-view/src/theme.rs):
// `tint` is the chroma of the surfaces, `onDark` the text on an accent fill. Change both together.
const APPS = {
  fasttrackstudio: { name: 'FastTrackStudio', hue: 190, tint: 0.014, onDark: '#0a0a0c', dark: '#2dd4c4', deep: '#0b6e63', ink: 'teal', host: 'https://fasttrackstudio.app' },
  session: { name: 'Session', hue: 255, tint: 0.02, onDark: '#06101c', dark: '#2e9bff', deep: '#0a56c0', ink: 'blue', host: 'https://session.fasttrackstudio.app' },
  ignition: { name: 'Ignition', hue: 60, tint: 0.006, onDark: '#190b04', dark: '#ff8a2b', deep: '#b24a08', ink: 'amber', host: 'https://ignition.fasttrackstudio.app' },
  signal: { name: 'Signal', hue: 150, tint: 0.017, onDark: '#051309', dark: '#2fd673', deep: '#0e7c42', ink: 'green', host: 'https://signal.fasttrackstudio.app' },
};

// ---------- a real screenshot, cropped (the apps' demo-library banner and sidebar are cropped away) ----------
const crop = (file, x, y, w, h, alt, W = 1440, H = 900) =>
  `<div class="crop" role="img" aria-label="${alt}" style="aspect-ratio:${w}/${h};background-image:url(shots/${file});background-size:${(W / w * 100).toFixed(3)}% auto;background-position:${(W === w ? 0 : x / (W - w) * 100).toFixed(3)}% ${(H === h ? 0 : y / (H - h) * 100).toFixed(3)}%"></div>`;
const win = (inner, cap) => `<figure class="win">${inner}<figcaption>${cap}</figcaption></figure>`;

const SHOTS = {
  igLooks: win(crop('ignition-desktop-looks.png', 248, 34, 1192, 866, 'Ignition on a desktop: the 3D stage lit red and cyan, the song’s sections and the transport under it'), 'Ignition · Looks · demo library'),
  igFx: win(crop('ignition-desktop-fx.png', 248, 34, 1192, 866, 'Ignition’s FX page over a dark stage with a single white spot'), 'Ignition · FX · demo library'),
  igPhone: win(crop('ignition-phone-ignition.png', 0, 34, 390, 810, 'Ignition’s busking console on a phone: hit, build, fill, groove and ending, an energy fader and a focus fader', 390, 844), 'Console · demo library'),
  seOverview: win(crop('session-desktop-overview.png', 270, 62, 1150, 600, 'A setlist overview: Sunday Morning, Dec 16, Chapel, two sections with three songs and a note'), 'Overview · demo library'),
  sePhoneOverview: win(crop('session-phone-overview.png', 0, 34, 390, 810, 'The same setlist on a phone', 390, 844), 'Phone · demo library'),
  seEditor: win(crop('session-desktop-editor.png', 248, 30, 1192, 700, 'Session’s editor: regions, markers, tempo and key rows above seven tracks'), 'Session · Editor · demo library'),
  seMixer: win(crop('session-desktop-mixer.png', 250, 30, 600, 760, 'Session’s mixer: seven channels with FX slots, routing, mute, solo and faders'), 'Session · Mixer · demo library'),
  sgSwitches: win(crop('signal-desktop-switches.png', 252, 34, 1184, 856, 'Signal’s switches: ten big coloured tiles, Clean, Crunch, Drive, Lead, Ambient, Boost, Octave, Delay and Tap'), 'Signal · Switches · demo library'),
  sgMacros: win(crop('signal-desktop-macros.png', 252, 34, 1184, 856, 'Signal’s macros: pre-comp, gain, comp, boost, space, output, gate, drive, tone, mod, delay and width'), 'Signal · Macros · demo library'),
  sgPhone: win(crop('signal-phone-signal.png', 0, 34, 390, 810, 'Signal on a phone: Worship Guitar, five stacks, eleven patches, a controller with a Load rig button', 390, 844), 'Phone · demo library'),
};

// ---------- coded previews (design previews of screens that do not exist yet, labelled) ----------
const strip = (secs, on = -1) => `<div class="sstrip" aria-hidden="true">${secs.map((s, i) => `<span class="${s[1]}${i === on ? ' on' : ''}" style="flex:${s[2] || 1}">${s[0]}</span>`).join('')}</div>`;
const SECTIONS = [['VS 1', 'vs', 2], ['CH 1', 'ch', 2], ['VS 2', 'vs', 2], ['INST', 'vs', 1], ['BR', 'br', 1], ['CH 2', 'ch', 2]];

const chartMock = `
<figure class="mock chartmock">
  <div class="mock-bar"><b>Steady Ground</b><span class="mono">Ab · 72 BPM · 2:23</span><span class="pill">Reference</span></div>
  <div class="playrow"><button class="play" aria-label="Play reference"><svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true"><path d="M8 5.5v13l11-6.5z" fill="currentColor"/></svg></button><span class="mono tm">0:42</span>${strip(SECTIONS, 1)}<span class="mono tm">2:23</span></div>
  <div class="cols">
    <div class="chart" aria-label="Chart">
      <p class="lab mono">CH 1</p>
      <div class="bars"><span class="bar now"><i>Ab</i></span><span class="bar"><i>Db</i></span><span class="bar"><i>Eb</i></span><span class="bar"><i>Fm</i><i>Db</i></span></div>
      <div class="bars"><span class="bar"><i>Ab</i></span><span class="bar"><i>Db</i></span><span class="bar"><i>Eb</i></span><span class="bar"><i>Ab</i></span></div>
    </div>
    <div class="lyrics" aria-label="Lyrics">
      <p class="dimline">Hold me where the floor is firm</p>
      <p class="curline">Every step I’m learning</p>
      <p class="dimline">Steady ground beneath my feet</p>
    </div>
  </div>
  <p class="notes"><b>Notes</b> Bring the capo for Paper Boats.</p>
  <figcaption>Design preview · synthetic chart and lyrics · not the shipped screen</figcaption>
</figure>`;

const reviewMock = `
<figure class="mock reviewmock">
  <div class="mock-bar"><b>Mix v3 · Steady Ground</b><span class="pill">Awaiting approval</span></div>
  <div class="wave" aria-hidden="true">${Array.from({ length: 64 }, (_, i) => `<i style="height:${18 + Math.round(Math.abs(Math.sin(i * 0.55) * Math.cos(i * 0.13)) * 62)}%"></i>`).join('')}<u class="head" style="left:31%"></u><em class="pin" style="left:18%">1</em><em class="pin" style="left:57%">2</em></div>
  <ul class="comments">
    <li><span class="mono">0:26</span><p>Vocal is a touch far back in the first verse.</p></li>
    <li><span class="mono">1:21</span><p>Love the bridge. Bring the bass up in the chorus.</p></li>
  </ul>
  <div class="actions"><span class="btn ghost small">Reply</span><span class="btn small primary">Approve this version</span></div>
  <figcaption>Design preview · synthetic comments · not the shipped screen</figcaption>
</figure>`;

const timelineMock = `
<figure class="mock tlmock">
  <div class="mock-bar"><b>Steady Ground</b><span class="mono">the song’s show</span><span class="pill">Seek: state, not replay</span></div>
  <div class="tl">
    <div class="row"><span class="lane mono">Sections</span>${strip(SECTIONS, 1)}</div>
    <div class="row"><span class="lane mono">Looks</span><div class="track"><b style="left:0;width:32%">Wash · warm</b><b style="left:33%;width:30%" class="b2">Wash · cool, wide</b><b style="left:64%;width:12%" class="b3">Blackout</b><b style="left:77%;width:23%" class="b2">Wash · cool, wide</b></div></div>
    <div class="row"><span class="lane mono">Effects</span><div class="track"><b style="left:22%;width:11%" class="fx">Build</b><b style="left:46%;width:14%" class="fx">Chase · left to right</b><b style="left:84%;width:16%" class="fx">Strobe · hit</b></div></div>
    <div class="row"><span class="lane mono">Focus</span><div class="track"><b style="left:0;width:63%" class="ft">Front of stage</b><b style="left:64%;width:36%" class="ft">All</b></div></div>
    <u class="ph" style="left:calc(88px + (100% - 88px) * .3)"></u>
  </div>
  <figcaption>Design preview · looks name roles and sides, never fixtures · synthetic show</figcaption>
</figure>`;

const mcpMock = `
<figure class="mock mcpmock">
  <pre class="term"><code><span class="dim">$</span> claude mcp add ignition -- ignition mcp
<span class="ok">✓</span> ignition connected · tools: actions · describe · script · studio.use_song</code></pre>
  <div class="chat">
    <p class="you"><span class="mono">You</span>The second chorus should feel bigger than the first. Cool wash, wider focus, and a build leading in.</p>
    <p class="agent"><span class="mono">Agent</span>Reading the show’s sections, then adding a build before CH 2 and widening the wash from CH 2. One undo step.</p>
  </div>
  <figcaption>Illustrative conversation · tools named as in Ignition’s MCP docs</figcaption>
</figure>`;

const followMock = `
<figure class="mock followmock">
  <div class="mock-bar"><b>Steady Ground</b><span class="mono">Bar 13 · beat 2</span><span class="pill">Following Session</span></div>
  <div class="tl">
    <div class="row"><span class="lane mono">Song</span>${strip(SECTIONS, 1)}</div>
    <div class="row"><span class="lane mono">Patch</span><div class="track"><b style="left:0;width:20%">Clean</b><b style="left:20%;width:20%" class="on">Drive</b><b style="left:40%;width:20%">Clean</b><b style="left:60%;width:10%">Lead</b><b style="left:70%;width:10%">Ambient</b><b style="left:80%;width:20%">Drive</b></div></div>
    <u class="ph" style="left:calc(88px + (100% - 88px) * .3)"></u>
  </div>
  <div class="chart" aria-label="Chart">
    <p class="lab mono">CH 1</p>
    <div class="bars"><span class="bar now"><i>Ab</i></span><span class="bar"><i>Db</i></span><span class="bar"><i>Eb</i></span><span class="bar"><i>Fm</i><i>Db</i></span></div>
    <p class="next mono">Next · VS 2 at bar 17 → Clean</p>
  </div>
  <figcaption>Design preview · synthetic song and patches · not the shipped screen</figcaption>
</figure>`;

const insideMock = `
<figure class="mock insidemock">
  <div class="two">
    <div class="host">
      <p class="mono lab">In process · on a Session track</p>
      <div class="trk"><span>Guitar</span><div class="ins"><i class="sig">Signal · Clean</i><i>EQ</i></div></div>
      <p class="cap">State saved in the session. Parameters and automation are the track’s lanes.</p>
    </div>
    <div class="host">
      <p class="mono lab">Remote · its own machine</p>
      <div class="trk"><span>Guitar</span><div class="ins"><i class="sig remote">Signal on Stage Left →</i></div></div>
      <p class="cap">Plays the same patches against the shared transport, next to the amp.</p>
    </div>
  </div>
  <figcaption>Diagram · one processing core, two hostings</figcaption>
</figure>`;

const hubMock = `
<figure class="mock hub">
  <a class="node fts" href="${APPS.fasttrackstudio.host}"><b>FastTrackStudio</b><span>teams · set · notes · shares · reviews</span></a>
  <div class="spokes">
    <a class="node session" href="${APPS.session.host}"><b>Session</b><span>plays the tracks, mixes, edits</span></a>
    <a class="node ignition" href="${APPS.ignition.host}"><b>Ignition</b><span>plays the lights</span></a>
    <a class="node signal" href="${APPS.signal.host}"><b>Signal</b><span>plays the rig</span></a>
  </div>
  <figcaption>Each app pulls the set from FastTrackStudio. Same sign-in, same storage.</figcaption>
</figure>`;

// ---------- the download block (baked from today’s release, upgraded in the page) ----------
const baked = FTS.baked;
const downloadBlock = (rows, id = 'download') => `
<div class="dl" id="${id}" data-rows="${rows.join(',')}">
  <div class="dl-head">
    <p class="rel"><b class="mono" data-rel-version>Studio ${baked.version}</b> <span data-rel-date>29 Nov 2026</span> · <a href="https://github.com/${FTS.repo}/releases/latest">Release notes</a> · <a href="https://github.com/${FTS.repo}/releases/latest/download/SHA256SUMS">SHA256SUMS</a> (signed with minisign)</p>
    <p class="rel-note" data-rel-note hidden>GitHub didn’t answer, so these are the last release this page knew. <a href="https://github.com/${FTS.repo}/releases">All releases</a>.</p>
  </div>
  <div class="dl-grid" role="table" aria-label="Downloads">
    <div class="dl-row dl-cols" role="row"><span role="columnheader"></span><span role="columnheader">macOS</span><span role="columnheader">Linux</span><span role="columnheader">iPhone &amp; iPad</span><span role="columnheader">Browser</span></div>
    ${rows.map((k) => `
    <div class="dl-row" role="row" data-app="${k}" style="--row:var(--c-${k})">
      <span class="who" role="rowheader"><i class="dot"></i>${APPS[k].name}</span>
      <span role="cell" data-label="macOS" data-os="macos">${ftsCell(k, 'macos', baked.assets)}</span>
      <span role="cell" data-label="Linux" data-os="linux">${ftsCell(k, 'linux', baked.assets)}</span>
      <span role="cell" data-label="iPhone &amp; iPad"><a class="cell ios" href="#testflight-${k}"><b>TestFlight</b><span>Beta · invite</span></a></span>
      <span role="cell" data-label="Browser"><a class="cell web" href="${k === 'fasttrackstudio' ? '/home' : APPS[k].host + '/home'}"><b>Open</b><span>in browser</span></a></span>
    </div>`).join('')}
  </div>
  <p class="dl-foot">macOS builds are for Apple silicon and are signed and notarized. Windows isn’t built yet. <span data-studio-note>Until each app ships its own installer, the macOS and Linux downloads are the Studio build, which includes all four.</span></p>
</div>`;

// ---------- shared CSS ----------
const css = (A) => `
:root{color-scheme:light dark;--H:${A.hue};--T:${A.tint};
  --c-fasttrackstudio:${APPS.fasttrackstudio.dark};--c-session:${APPS.session.dark};--c-ignition:${APPS.ignition.dark};--c-signal:${APPS.signal.dark};
  --acc-bright:${A.dark};--acc-deep:${A.deep};
  --ground:oklch(0.972 0.007 var(--H));--panel:oklch(0.995 0.003 var(--H));--panel2:oklch(0.94 0.011 var(--H));--hair:oklch(0.86 0.011 var(--H));
  --fg:oklch(0.19 0.015 var(--H));--mid:oklch(0.36 0.015 var(--H));--dim:oklch(0.46 0.015 var(--H));
  --accent:var(--acc-deep);--on-accent:#fff;--wash:color-mix(in oklab,var(--acc-bright) 16%,var(--ground));
  --shadow:0 30px 60px -28px rgb(20 20 30 / .35),0 2px 6px rgb(20 20 30 / .08);
  --display:"Archivo","Noto Sans",system-ui,sans-serif;--body:"Noto Sans",system-ui,sans-serif;--mono:"JetBrains Mono",ui-monospace,monospace;
  --ease:cubic-bezier(.16,1,.3,1)}
@media (prefers-color-scheme:dark){:root:not([data-theme=light]){--ground:oklch(0.135 calc(var(--T)*.8) var(--H));--panel:oklch(0.19 var(--T) var(--H));--panel2:oklch(0.235 calc(var(--T)*1.05) var(--H));--hair:oklch(0.3 calc(var(--T)*1.05) var(--H));
  --fg:oklch(0.955 0.006 var(--H));--mid:oklch(0.8 0.01 var(--H));--dim:oklch(0.7 0.012 var(--H));--accent:var(--acc-bright);--on-accent:${A.onDark};
  --wash:color-mix(in oklab,var(--acc-bright) 14%,var(--ground));--shadow:0 36px 70px -30px rgb(0 0 0 / .8),0 2px 8px rgb(0 0 0 / .4)}}
:root[data-theme=dark]{--ground:oklch(0.135 calc(var(--T)*.8) var(--H));--panel:oklch(0.19 var(--T) var(--H));--panel2:oklch(0.235 calc(var(--T)*1.05) var(--H));--hair:oklch(0.3 calc(var(--T)*1.05) var(--H));
  --fg:oklch(0.955 0.006 var(--H));--mid:oklch(0.8 0.01 var(--H));--dim:oklch(0.7 0.012 var(--H));--accent:var(--acc-bright);--on-accent:${A.onDark};
  --wash:color-mix(in oklab,var(--acc-bright) 14%,var(--ground));--shadow:0 36px 70px -30px rgb(0 0 0 / .8),0 2px 8px rgb(0 0 0 / .4)}
*{box-sizing:border-box}
html{scroll-behavior:smooth;scroll-padding-top:104px;-webkit-text-size-adjust:100%}
body{margin:0;background:var(--ground);color:var(--fg);font:400 1.0625rem/1.6 var(--body);-webkit-font-smoothing:antialiased;
  scrollbar-color:color-mix(in oklab,var(--fg) 30%,transparent) transparent}
::selection{background:var(--acc-bright);color:#0a0a0c}
:focus-visible{outline:2px solid var(--accent);outline-offset:3px;border-radius:6px}
a{color:inherit;text-decoration-color:color-mix(in oklab,var(--fg) 35%,transparent);text-underline-offset:.2em}
a:hover{text-decoration-color:var(--accent)}
img,svg{max-width:100%}
.wrap{width:min(1240px,100% - 32px);margin-inline:auto}
@media(min-width:760px){.wrap{width:min(1240px,100% - 64px)}}
.mono{font-family:var(--mono);letter-spacing:.02em}
h1,h2,h3{font-family:var(--display);font-variation-settings:"wdth" 108;text-wrap:balance;margin:0}
h1{font-weight:800;font-size:clamp(2.55rem,6.4vw,4.9rem);line-height:.98;letter-spacing:-.025em}
h1.long{font-size:clamp(2.35rem,5.6vw,4.3rem)}
.split>*,.hero-grid>*,.pair>*,.cols>*,.two>*{min-width:0}
.mock{max-width:100%}
h2{font-weight:750;font-size:clamp(1.9rem,4.2vw,3.1rem);line-height:1.04;letter-spacing:-.02em}
h3{font-weight:700;font-size:1.25rem;line-height:1.2;letter-spacing:-.01em}
p{margin:0;text-wrap:pretty}
.lede{font-size:clamp(1.1rem,1.6vw,1.3rem);line-height:1.55;color:var(--mid);max-width:38em}
.body{color:var(--mid);max-width:36em}

/* header: wordmark, the family, the one account action; the strip under it is the page played as a song */
.top{position:sticky;top:0;z-index:30;background:color-mix(in oklab,var(--ground) 92%,transparent);backdrop-filter:blur(14px);border-bottom:1px solid var(--hair)}
.top-in{display:flex;align-items:center;gap:20px;height:60px}
.mark{display:flex;align-items:center;gap:10px;font:800 1.05rem var(--display);font-variation-settings:"wdth" 112;letter-spacing:-.01em;text-decoration:none}
.mark svg{width:26px;height:26px;flex:none}
.fam{display:none;gap:4px;margin-left:12px}
.fam a{display:flex;align-items:center;gap:8px;padding:8px 12px;border-radius:99px;text-decoration:none;font-size:.9375rem;color:var(--mid)}
.fam a:hover{background:var(--panel2);color:var(--fg)}
.fam a[aria-current]{color:var(--fg);background:var(--panel2)}
.fam .d{width:8px;height:8px;border-radius:50%;background:var(--c)}
.fam-m{margin-left:auto;position:relative}
.fam-m summary{list-style:none;cursor:pointer;padding:9px 14px;border-radius:99px;border:1px solid var(--hair);font-size:.9rem;color:var(--mid)}
.fam-m summary::-webkit-details-marker{display:none}
.fam-m div{position:absolute;right:0;top:calc(100% + 8px);min-width:210px;background:var(--panel);border:1px solid var(--hair);border-radius:16px;padding:6px;box-shadow:0 12px 24px -10px rgb(0 0 0 / .45)}
.fam-m a{display:flex;gap:10px;align-items:center;padding:11px 12px;border-radius:10px;text-decoration:none}
.fam-m a:hover{background:var(--panel2)}
.acct{display:flex;gap:8px;align-items:center}
@media(min-width:900px){.fam{display:flex}.fam-m{display:none}.acct{margin-left:auto}}
html[data-auth=in] .when-out,html:not([data-auth=in]) .when-in{display:none!important}
.sstrip{display:flex;gap:2px;height:100%;min-width:0}
.sstrip span{display:flex;align-items:center;justify-content:center;font:600 .625rem var(--mono);letter-spacing:.06em;color:#e9e7e2;border-radius:3px;min-width:0;overflow:hidden;white-space:nowrap}
.sstrip .vs{background:#1f6b4a}.sstrip .ch{background:#1e3a6e}.sstrip .br{background:#4a3478}
.sstrip .on{outline:2px solid var(--accent);outline-offset:-2px}
.pstrip{position:relative;height:26px;padding-bottom:5px}
.pstrip-in{position:relative;display:flex;gap:2px;height:100%}
.pstrip a{flex:var(--w,1);display:flex;align-items:center;justify-content:center;border-radius:4px;background:var(--panel2);color:var(--dim);font:600 .6563rem var(--mono);letter-spacing:.07em;text-transform:uppercase;text-decoration:none;min-width:0;overflow:hidden;white-space:nowrap;transition:background .3s var(--ease),color .3s var(--ease)}
.pstrip a.on{background:var(--accent);color:var(--on-accent)}
.pstrip .head{position:absolute;top:-3px;bottom:-3px;width:2px;background:var(--fg);border-radius:2px;left:var(--p,0%);pointer-events:none;transition:left .15s linear}
@media(max-width:560px){.pstrip a{font-size:.5625rem;letter-spacing:.02em;padding:0 2px}}

/* buttons */
.btn{display:inline-flex;align-items:center;justify-content:center;gap:10px;min-height:48px;padding:0 22px;border-radius:99px;font:600 1rem var(--body);white-space:nowrap;text-decoration:none;border:1.5px solid var(--hair);background:var(--panel);color:var(--fg);cursor:pointer;transition:transform .25s var(--ease),background .2s,border-color .2s}
.btn:hover{border-color:var(--fg);transform:translateY(-1px)}
.btn:active{transform:none}
.btn.primary{background:var(--accent);border-color:var(--accent);color:var(--on-accent)}
.btn.primary:hover{filter:brightness(1.08);border-color:var(--accent)}
.btn.ghost{background:transparent}
.btn.small{min-height:38px;padding:0 16px;font-size:.9rem}
.btn small{font:500 .78rem var(--mono);opacity:.8}
@media(max-width:560px){.cta .btn{width:100%;flex-direction:column;gap:2px;padding:10px 20px;min-height:58px;white-space:normal;text-align:center}.cta .btn small{display:block}}
.btn[aria-disabled=true]{opacity:.5;pointer-events:none}

/* hero: one saturated field carries the app’s colour; the product overlaps it */
.hero{padding:clamp(28px,5vw,72px) 0 clamp(36px,6vw,88px)}
.hero-grid{display:grid;gap:36px;align-items:center}
@media(min-width:980px){.hero-grid{grid-template-columns:minmax(0,5.6fr) minmax(0,6fr);gap:48px}}
.hero h1{margin-bottom:20px}
.cta{display:flex;flex-wrap:wrap;gap:12px;margin-top:30px}
.hero-meta{margin-top:16px;font-size:.9rem;color:var(--dim);display:flex;flex-wrap:wrap;gap:6px 18px}
.hero-meta a{color:var(--mid)}
.field{position:relative;background:var(--acc-bright);border-radius:28px;padding:clamp(18px,3vw,36px);isolation:isolate}
.field::after{content:"";position:absolute;inset:0;border-radius:inherit;box-shadow:inset 0 0 0 1px rgb(0 0 0 / .12);pointer-events:none}
.field .win{margin:0}
.field .phone{position:absolute;right:clamp(-10px,-1vw,0px);bottom:clamp(-30px,-3vw,-14px);width:min(26%,190px);display:none}
@media(min-width:700px){.field .phone{display:block}.field{margin-right:clamp(0px,1vw,16px);margin-bottom:24px}}
.win{background:var(--panel);border:0;border-radius:14px;overflow:hidden;box-shadow:var(--shadow)}
.win figcaption{font:500 .6875rem var(--mono);letter-spacing:.04em;color:var(--dim);padding:8px 12px;border-top:1px solid var(--hair);background:var(--panel)}
.crop{width:100%;background-repeat:no-repeat;background-color:#050506}

/* sections */
section{padding:clamp(48px,8vw,112px) 0}
.band{background:var(--panel);border-block:1px solid var(--hair)}
.split{display:grid;gap:36px;align-items:center}
@media(min-width:900px){.split{grid-template-columns:repeat(12,1fr);gap:56px}.split>.t{grid-column:span 5}.split>.v{grid-column:span 7}.split.flip>.t{grid-column:8/span 5;grid-row:1}.split.flip>.v{grid-column:1/span 7;grid-row:1}.split.wide>.t{grid-column:span 4}.split.wide>.v{grid-column:span 8}}
.split.narrow-v>.v{max-width:520px;justify-self:center;width:100%}
.t h2{margin-bottom:18px}
.facts{margin:26px 0 0;padding:0;display:grid;gap:0}
.facts div{display:grid;grid-template-columns:minmax(0,10.5rem) 1fr;gap:6px 18px;padding:13px 0;border-top:1px solid var(--hair)}
.facts dt{font-weight:650;color:var(--fg)}
.facts dd{margin:0;color:var(--mid)}
@media(max-width:520px){.facts div{grid-template-columns:1fr}}
.sub-ln{margin-top:22px;display:flex;gap:18px;flex-wrap:wrap;font-weight:600}
.sub-ln a{color:var(--accent)}
.pair{display:grid;gap:20px}
@media(min-width:760px){.pair{grid-template-columns:1fr 1fr;align-items:start}}

/* previews: coded, labelled */
.mock{margin:0;background:var(--panel);border:1px solid var(--hair);border-radius:18px;padding:clamp(14px,2.4vw,24px);overflow:hidden}
.tlmock{overflow:visible}
.mock figcaption{margin-top:16px;font:500 .6875rem var(--mono);letter-spacing:.04em;color:var(--dim)}
.mock-bar{display:flex;align-items:center;gap:12px;flex-wrap:wrap;margin-bottom:16px}
.mock-bar b{font:700 1.15rem var(--display);font-variation-settings:"wdth" 108}
.mock-bar .mono{font-size:.78rem;color:var(--dim)}
.pill{margin-left:auto;font:600 .7rem var(--mono);letter-spacing:.05em;text-transform:uppercase;padding:5px 10px;border-radius:99px;background:var(--wash);color:var(--accent)}
.playrow{display:flex;align-items:center;gap:10px;height:34px;margin-bottom:18px}
.playrow .sstrip{flex:1;height:26px}
.play{width:34px;height:34px;border-radius:50%;border:0;background:var(--accent);color:var(--on-accent);display:grid;place-items:center;flex:none}
.playrow .tm{font-size:.75rem;color:var(--dim)}
.duop{min-width:0}
.duo{display:grid;grid-template-columns:1fr minmax(0,31%);gap:16px;align-items:end}
@media(max-width:560px){.duo{grid-template-columns:1fr 38%}}
.cols{display:grid;gap:18px}
@media(min-width:620px){.cols{grid-template-columns:1.15fr 1fr}}
.chart,.lyrics{border:1px solid var(--hair);border-radius:12px;padding:14px;background:var(--ground)}
.lab{font-size:.7rem;color:var(--dim);margin-bottom:8px}
.bars{display:grid;grid-template-columns:repeat(4,1fr);margin-bottom:6px}
.bar{display:flex;gap:6px;justify-content:center;padding:10px 4px;border-inline:1px solid var(--hair);font:600 1.05rem var(--display);font-variation-settings:"wdth" 108}
.bar.now{background:var(--wash);color:var(--accent)}
.bar i{font-style:normal}
.lyrics{display:grid;align-content:center;gap:8px;font:700 1.2rem/1.25 var(--display);font-variation-settings:"wdth" 104}
.dimline{color:var(--dim);font-weight:600}
.curline{color:var(--fg)}
.notes{margin-top:16px;font-size:.92rem;color:var(--mid)}
.notes b{color:var(--fg);margin-right:8px}
.wave{position:relative;display:flex;align-items:center;gap:2px;height:96px;margin-bottom:16px;padding:0 2px}
.wave i{flex:1;background:color-mix(in oklab,var(--fg) 26%,transparent);border-radius:2px}
.wave .head{position:absolute;top:0;bottom:0;width:2px;background:var(--accent)}
.wave .pin{position:absolute;top:-10px;transform:translateX(-50%);width:22px;height:22px;border-radius:50%;background:var(--accent);color:var(--on-accent);font:700 .72rem var(--mono);display:grid;place-items:center;font-style:normal}
.comments{list-style:none;margin:0 0 16px;padding:0;display:grid;gap:10px}
.comments li{display:grid;grid-template-columns:3rem 1fr;gap:10px;padding:12px;border:1px solid var(--hair);border-radius:12px;background:var(--ground)}
.comments .mono{color:var(--accent);font-size:.85rem;padding-top:2px}
.comments p{color:var(--mid);font-size:.95rem}
.actions{display:flex;gap:10px;justify-content:flex-end}
.tl{position:relative;display:grid;gap:10px}
.tl .row{display:grid;grid-template-columns:78px 1fr;gap:10px;align-items:center}
.lane{font-size:.68rem;color:var(--dim);text-transform:uppercase}
.tl .sstrip{height:26px}
.track{position:relative;height:36px;background:var(--ground);border:1px solid var(--hair);border-radius:8px}
.track b{position:absolute;top:3px;bottom:3px;display:flex;align-items:center;padding:0 8px;border-radius:5px;background:var(--wash);color:var(--accent);font:600 .68rem var(--mono);overflow:hidden;white-space:nowrap;border:1px solid color-mix(in oklab,var(--accent) 45%,transparent)}
.track b.b2{background:color-mix(in oklab,#5b9dff 22%,var(--ground));color:var(--fg);border-color:color-mix(in oklab,#5b9dff 55%,transparent)}
.track b.b3{background:var(--panel2);color:var(--dim);border-color:var(--hair)}
.track b.fx{background:color-mix(in oklab,#f5d76e 22%,var(--ground));color:var(--fg);border-color:color-mix(in oklab,#f5d76e 55%,transparent)}
.track b.ft{background:color-mix(in oklab,#a07bff 22%,var(--ground));color:var(--fg);border-color:color-mix(in oklab,#a07bff 55%,transparent)}
.track b.on{background:var(--accent);color:var(--on-accent);border-color:var(--accent)}
.followmock .chart{margin-top:18px}
.split .body+.body{margin-top:14px}
.next{margin-top:4px;font-size:.78rem;color:var(--mid)}
.ph{position:absolute;top:-4px;bottom:-4px;width:2px;background:var(--fg);border-radius:2px;pointer-events:none}
.term{margin:0 0 18px;padding:16px;border-radius:12px;background:#0a0a0c;color:#e9e7e2;font:.82rem/1.7 var(--mono);overflow-x:auto}
.term .dim{color:#8d8b86}.term .ok{color:#2fd673}
.chat{display:grid;gap:10px}
.chat p{padding:14px 16px;border-radius:14px;font-size:.98rem;color:var(--mid);background:var(--ground);border:1px solid var(--hair)}
.chat .you{color:var(--fg)}
.chat .mono{display:block;font-size:.68rem;text-transform:uppercase;color:var(--accent);margin-bottom:4px}
.two{display:grid;gap:20px}
@media(min-width:680px){.two{grid-template-columns:1fr 1fr}}
.host{padding:16px;border:1px solid var(--hair);border-radius:14px;background:var(--ground)}
.host .lab{margin-bottom:14px}
.trk{display:grid;grid-template-columns:70px 1fr;gap:10px;align-items:center;padding:10px;border-radius:10px;background:var(--panel2)}
.trk>span{font-weight:650;font-size:.9rem}
.ins{display:flex;gap:6px;flex-wrap:wrap}
.ins i{font:600 .72rem var(--mono);font-style:normal;padding:8px 10px;border-radius:7px;border:1px solid var(--hair);background:var(--panel);color:var(--dim)}
.ins i.sig{background:var(--accent);border-color:var(--accent);color:var(--on-accent)}
.ins i.sig.remote{background:transparent;color:var(--accent);border:1.5px dashed var(--accent)}
.host .cap{margin-top:12px;font-size:.88rem;color:var(--mid)}
.hub{display:grid;gap:14px}
.node{display:flex;flex-direction:column;gap:4px;padding:18px 20px;border-radius:18px;border:1px solid var(--hair);background:var(--ground);text-decoration:none;transition:transform .3s var(--ease),border-color .2s}
.node:hover{transform:translateY(-3px);border-color:var(--c)}
.node b{font:750 1.25rem var(--display);font-variation-settings:"wdth" 108;display:flex;align-items:center;gap:10px}
.node b::before{content:"";width:10px;height:10px;border-radius:50%;background:var(--c)}
.node span{color:var(--mid);font-size:.93rem}
.node.fts{--c:var(--c-fasttrackstudio);background:var(--c);border-color:transparent}
.node.fts b,.node.fts span{color:#06201d}.node.fts b::before{background:#06201d}
.node.session{--c:var(--c-session)}.node.ignition{--c:var(--c-ignition)}.node.signal{--c:var(--c-signal)}
.spokes{display:grid;gap:14px}
@media(min-width:700px){.spokes{grid-template-columns:repeat(3,1fr)}}

/* modes */
.modes{display:grid;gap:0;border:1px solid var(--hair);border-radius:18px;overflow:hidden;background:var(--panel)}
.modes div{display:grid;gap:4px;padding:20px 22px;border-top:1px solid var(--hair)}
.modes div:first-child{border-top:0}
.modes dt{font:700 1.1rem var(--display);font-variation-settings:"wdth" 108}
.modes dd{margin:0;color:var(--mid)}
@media(min-width:760px){.modes div{grid-template-columns:150px 1fr;align-items:baseline}}

/* downloads */
.dl{margin-top:32px}
.rel{font-size:.95rem;color:var(--mid)}.rel b{color:var(--fg);font-size:.9rem;margin-right:8px}
.rel-note{margin-top:8px;padding:10px 14px;border-radius:10px;background:var(--wash);font-size:.9rem}
.dl-grid{margin-top:20px;border:1px solid var(--hair);border-radius:20px;background:var(--panel);overflow:hidden}
.dl-row{display:grid;grid-template-columns:minmax(150px,1.1fr) repeat(4,minmax(0,1fr));gap:10px;align-items:center;padding:14px 16px;border-top:1px solid var(--hair)}
.dl-row:first-child{border-top:0}
.dl-cols{font:600 .72rem var(--mono);letter-spacing:.06em;text-transform:uppercase;color:var(--dim);padding-block:12px}
.who{display:flex;align-items:center;gap:10px;font:700 1.12rem var(--display);font-variation-settings:"wdth" 108}
.dot{width:11px;height:11px;border-radius:50%;background:var(--row)}
.cell{display:flex;flex-direction:column;gap:1px;padding:10px 14px;border-radius:12px;border:1px solid var(--hair);text-decoration:none;background:var(--ground);min-height:54px;justify-content:center;transition:border-color .2s,transform .25s var(--ease)}
a.cell:hover{border-color:var(--accent);transform:translateY(-1px)}
.cell b{font:650 .95rem var(--body)}
.cell span{font:500 .72rem var(--mono);color:var(--dim)}
.cell.own b,.cell.bundled b{color:var(--accent)}
.cell.soon{opacity:.6;background:transparent;border-style:dashed}
.cell.ios b,.cell.web b{color:var(--fg)}
.dl-foot{margin-top:14px;font-size:.88rem;color:var(--dim);max-width:62em}
@media(max-width:820px){.dl-cols{display:none}.dl-row{grid-template-columns:1fr 1fr;gap:10px}.who{grid-column:1/-1}.dl-row [role=cell]::before{content:attr(data-label);display:block;font:600 .64rem var(--mono);letter-spacing:.06em;text-transform:uppercase;color:var(--dim);margin-bottom:4px}}

/* close and footer */
.close{text-align:left}
.close .wrap{display:grid;gap:28px}
.part{display:flex;gap:14px;flex-wrap:wrap;align-items:center;padding:22px 24px;border-radius:20px;background:var(--wash)}
.part p{flex:1 1 300px;color:var(--mid)}.part b{color:var(--fg)}
footer{padding:40px 0 56px;border-top:1px solid var(--hair);color:var(--dim);font-size:.92rem}
.foot{display:grid;gap:22px}
@media(min-width:760px){.foot{grid-template-columns:1.2fr 1fr 1fr}}
.foot h3{margin:0 0 10px;font:600 .72rem var(--mono);letter-spacing:.07em;text-transform:uppercase;color:var(--fg)}
.foot a{display:block;padding:4px 0;color:var(--mid);text-decoration:none}.foot a:hover{color:var(--fg);text-decoration:underline}

/* the comp's own controls: not part of the page */
.compbar{position:fixed;left:12px;bottom:12px;z-index:60;display:flex;gap:8px;flex-wrap:wrap;align-items:center;max-width:calc(100vw - 24px);padding:8px 10px;border-radius:14px;background:#111114;color:#e9e7e2;font:500 .7rem var(--mono);box-shadow:0 10px 30px rgb(0 0 0 / .4);border:1px solid #2a2a30}
.compbar b{color:#ff9a1f;letter-spacing:.06em}
.compbar select{font:inherit;background:#1b1b20;color:inherit;border:1px solid #33333a;border-radius:8px;padding:4px 6px}
@media(max-width:560px){.compbar{font-size:.62rem;gap:5px;padding:6px 8px}}

@media(prefers-reduced-motion:reduce){html{scroll-behavior:auto}*{transition:none!important}}
.reveal{opacity:1}
@media(prefers-reduced-motion:no-preference){.js .reveal{opacity:0;transform:translateY(18px);transition:opacity .8s var(--ease),transform .8s var(--ease)}.js .reveal.in{opacity:1;transform:none}}
`;

// ---------- the page script: account state, release, strip, comp controls ----------
const script = (key) => `
${logicSrc}
(function(){
  var root=document.documentElement; root.classList.add('js');
  var qs=new URLSearchParams(location.search);
  // signed in? presence of Drive's tokens on THIS origin (never read or sent anywhere)
  function signedIn(){try{if(localStorage.getItem('drive:auth'))return true}catch(e){}return /(?:^|; )drive_token=/.test(document.cookie)}
  var forced=qs.get('auth')||sessionStorage.getItem('comp:auth');
  root.dataset.auth=(forced?forced==='in':signedIn())?'in':'out';
  // theme (comp control)
  var th=qs.get('theme')||sessionStorage.getItem('comp:theme'); if(th&&th!=='auto')root.dataset.theme=th;
  // release: baked links work without JS; this refreshes them from GitHub (60/h per IP unauthenticated, so cached 10 min)
  var CK='fts:release';
  function parse(j){return{tag:j.tag_name,version:j.tag_name.replace(/^\\D+/,''),date:j.published_at,assets:j.assets.map(function(a){return{name:a.name,size:a.size,url:a.browser_download_url}})}}
  function fetchLatest(){
    try{var c=JSON.parse(sessionStorage.getItem(CK)||'null');if(c&&Date.now()-c.t<6e5)return Promise.resolve(c.r)}catch(e){}
    if((sessionStorage.getItem('comp:rel')||qs.get('releases'))==='offline')return Promise.reject(new Error('simulated'));
    return fetch('https://api.github.com/repos/'+FTS.repo+'/releases/latest',{headers:{Accept:'application/vnd.github+json'}}).then(function(r){if(!r.ok)throw new Error(r.status);return r.json()}).then(function(j){var r=parse(j);try{sessionStorage.setItem(CK,JSON.stringify({t:Date.now(),r:r}))}catch(e){}return r});
  }
  function fmt(d){return new Date(d).toLocaleDateString('en-GB',{day:'numeric',month:'short',year:'numeric',timeZone:'UTC'})}
  function paint(rel,live){
    document.querySelectorAll('.dl-row[data-app]').forEach(function(row){var app=row.dataset.app;
      ['macos','linux'].forEach(function(os){var c=row.querySelector('[data-os='+os+']');if(c)c.innerHTML=ftsCell(app,os,rel.assets)})});
    document.querySelectorAll('[data-rel-version]').forEach(function(e){e.textContent=(rel.assets.some(function(a){return /^Studio-/.test(a.name)})&&!rel.assets.some(function(a){return /^(Session|Ignition|Signal|FastTrackStudio)-/.test(a.name)})?'Studio ':'')+rel.version});
    document.querySelectorAll('[data-rel-date]').forEach(function(e){e.textContent=fmt(rel.date)});
    document.querySelectorAll('[data-rel-note]').forEach(function(e){e.hidden=live});
    hero(rel);
  }
  // hero button follows the visitor's platform; Apple silicon can't be told from Intel in a browser, and only arm64 ships
  function plat(){var u=navigator.userAgent,p=(navigator.userAgentData&&navigator.userAgentData.platform)||navigator.platform||'';
    if(/iPhone|iPad/.test(u))return'ios';if(/Mac/i.test(p+u))return'macos';if(/Linux|X11/i.test(p+u)&&!/Android/.test(u))return'linux';return'other'}
  function hero(rel){var b=document.querySelector('[data-hero-dl]');if(!b)return;var app=b.dataset.heroDl,p=plat();
    var os=(p==='macos'||p==='linux')?p:'macos',pick=ftsPick(app,os,rel.assets);
    if(p==='ios'){b.href='#testflight-'+app;b.innerHTML='Get it on TestFlight';return}
    if(pick.state==='soon'){b.href='#download';b.innerHTML='See downloads';return}
    b.href=pick.asset.url;
    b.innerHTML='Download for '+(os==='macos'?'macOS':'Linux')+' <small>'+(pick.state==='bundled'?'Studio ':'')+rel.version+' · '+(os==='macos'?'Apple silicon · ':'')+ftsMB(pick.asset.size)+'</small>';
    var o=document.querySelector('[data-hero-other]');if(o)o.textContent=os==='macos'?'Linux':'macOS';}
  paint(FTS.baked,true);
  fetchLatest().then(function(r){paint(r,true)}).catch(function(){paint(FTS.baked,false)});

  // the strip: the page's sections as a song, a playhead on the scroll
  var secs=[].slice.call(document.querySelectorAll('section[data-strip]')),bar=document.querySelector('.pstrip-in');
  if(bar&&secs.length){secs.forEach(function(s){var a=document.createElement('a');a.href='#'+s.id;a.textContent=s.dataset.strip;a.style.setProperty('--w',s.dataset.w||1);bar.appendChild(a)});
    var head=document.createElement('i');head.className='head';bar.appendChild(head);var links=[].slice.call(bar.querySelectorAll('a'));
    function tick(){var y=scrollY+innerHeight*.35,cur=0;secs.forEach(function(s,i){if(s.offsetTop<=y)cur=i});
      links.forEach(function(l,i){l.classList.toggle('on',i===cur);if(i===cur)l.setAttribute('aria-current','true');else l.removeAttribute('aria-current')});
      var s=secs[cur],within=Math.min(1,Math.max(0,(y-s.offsetTop)/Math.max(1,s.offsetHeight))),l=links[cur],
        bw=bar.getBoundingClientRect().width,left=l.offsetLeft+within*l.offsetWidth;head.style.setProperty('--p',(left/bw*100)+'%')}
    addEventListener('scroll',tick,{passive:true});addEventListener('resize',tick);tick();}
  if('IntersectionObserver' in window){var io=new IntersectionObserver(function(es){es.forEach(function(e){if(e.isIntersecting){e.target.classList.add('in');io.unobserve(e.target)}})},{threshold:.12});document.querySelectorAll('.reveal').forEach(function(e){io.observe(e)})}else document.querySelectorAll('.reveal').forEach(function(e){e.classList.add('in')});

  // comp controls
  var cb=document.querySelector('.compbar');
  cb.querySelector('[name=theme]').value=th||'auto';cb.querySelector('[name=auth]').value=root.dataset.auth;cb.querySelector('[name=rel]').value=sessionStorage.getItem('comp:rel')||'live';
  cb.addEventListener('change',function(e){var n=e.target.name,v=e.target.value;
    if(n==='theme'){sessionStorage.setItem('comp:theme',v);if(v==='auto')delete root.dataset.theme;else root.dataset.theme=v}
    if(n==='auth'){sessionStorage.setItem('comp:auth',v);root.dataset.auth=v}
    if(n==='rel'){sessionStorage.setItem('comp:rel',v);sessionStorage.removeItem(CK);fetchLatest().then(function(r){paint(r,true)}).catch(function(){paint(FTS.baked,false)})}});
})();
`;

// ---------- chrome shared by the four pages ----------
const logo = (A) => `<svg viewBox="0 0 32 32" aria-hidden="true"><rect width="32" height="32" rx="8" fill="${A.dark}"/><path d="M7 21h4v-8h4v8h4V9h6" fill="none" stroke="#0a0a0c" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/></svg>`;
const header = (key) => {
  const A = APPS[key];
  const fam = Object.entries(APPS).map(([k, a]) => `<a href="${a.host}/"${k === key ? ' aria-current="page"' : ''} style="--c:${a.dark}"><i class="d"></i>${a.name}</a>`).join('');
  return `
<header class="top">
  <div class="wrap">
    <div class="top-in">
      <a class="mark" href="/" aria-label="${A.name}, home">${logo(A)}<span>${A.name}</span></a>
      <nav class="fam" aria-label="The family">${fam}</nav>
      <details class="fam-m"><summary>Apps</summary><div>${fam}</div></details>
      <div class="acct">
        <a class="btn small ghost when-out" href="/home">Sign in</a>
        <a class="btn small primary when-in" href="/home">Open app</a>
      </div>
    </div>
    <div class="pstrip" aria-label="On this page"><div class="pstrip-in"></div></div>
  </div>
</header>`;
};
const footer = (key) => `
<footer>
  <div class="wrap foot">
    <div><a class="mark" href="/" style="margin-bottom:12px">${logo(APPS[key])}<span>${APPS[key].name}</span></a><p>One family of apps for the band, the room and the rig. Version ${baked.version}.</p></div>
    <div><h3>The family</h3>${Object.values(APPS).map((a) => `<a href="${a.host}/">${a.name}</a>`).join('')}</div>
    <div><h3>Get it</h3><a href="https://github.com/${FTS.repo}/releases/latest">Latest release</a><a href="https://github.com/${FTS.repo}/releases">All releases</a><a href="/home">Open in browser</a><a href="/home">Sign in</a></div>
  </div>
</footer>`;
const compbar = `<div class="compbar" role="group" aria-label="Comp controls (not part of the page)"><b>COMP</b>
<label>theme <select name="theme"><option>auto</option><option>light</option><option>dark</option></select></label>
<label>visitor <select name="auth"><option value="out">signed out</option><option value="in">signed in</option></select></label>
<label>releases <select name="rel"><option value="live">live (GitHub)</option><option value="offline">API unreachable</option></select></label></div>`;

const heroActions = (key, extra = '') => `
<div class="cta">
  <a class="btn primary" data-hero-dl="${key}" href="#download">Download <small>${baked.version}</small></a>
  <a class="btn" href="/home"><span class="when-out">Open in browser</span><span class="when-in">Open app</span></a>
</div>
<p class="hero-meta">${extra}<span>Also for <span data-hero-other>Linux</span> and <a href="#download">iPhone &amp; iPad on TestFlight</a></span><a href="https://github.com/${FTS.repo}/releases">All releases</a></p>`;

const page = (key, { title, desc, h1, lede, hero, sections, ogAlt }) => {
  const A = APPS[key];
  const url = A.host + '/';
  const ld = { '@context': 'https://schema.org', '@type': 'SoftwareApplication', name: A.name, applicationCategory: 'MultimediaApplication', operatingSystem: 'macOS, Linux, iOS, Web', url, description: desc, publisher: { '@type': 'Organization', name: 'FastTrackStudios' } };
  return `<!doctype html>
<html lang="en" data-app="${key}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>${title}</title>
<meta name="description" content="${desc}">
<link rel="canonical" href="${url}">
<meta name="theme-color" content="#0b0b0d" media="(prefers-color-scheme: dark)"><meta name="theme-color" content="#f6f6f4" media="(prefers-color-scheme: light)">
<meta property="og:type" content="website"><meta property="og:site_name" content="${A.name}"><meta property="og:title" content="${title}"><meta property="og:description" content="${desc}">
<meta property="og:url" content="${url}"><meta property="og:image" content="${url}og.png"><meta property="og:image:alt" content="${ogAlt}">
<meta name="twitter:card" content="summary_large_image">
<script type="application/ld+json">${JSON.stringify(ld)}</script>
<link rel="preconnect" href="https://fonts.googleapis.com"><link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link href="https://fonts.googleapis.com/css2?family=Archivo:wdth,wght@100..125,500..900&family=JetBrains+Mono:wght@400..700&family=Noto+Sans:wght@400;500;600;700&display=swap" rel="stylesheet">
<style>${css(A)}</style>
</head>
<body>
<!-- COMP: ${A.name}'s landing at "/". Everything but "/" is the app (home: "/home"); the landing's files live under "/_site/". Screens marked "Design preview" are coded stand-ins; the rest are real screenshots of today's web apps (demo library). -->
${header(key)}
<main>
<section class="hero" id="top" data-strip="Intro" data-w="1">
  <div class="wrap hero-grid">
    <div>
      <h1${h1.length>30?' class="long"':''}>${h1}</h1>
      <p class="lede">${lede}</p>
      ${heroActions(key, hero.meta || '')}
    </div>
    <div class="field">${hero.visual}${hero.phone ? `<div class="phone">${hero.phone}</div>` : ''}</div>
  </div>
</section>
${sections}
</main>
${footer(key)}
${compbar}
<script>${script(key)}</script>
</body>
</html>
`;
};

const sec = (id, label, w, cls, inner) => `<section id="${id}" data-strip="${label}" data-w="${w}"${cls ? ` class="${cls}"` : ''}><div class="wrap">${inner}</div></section>`;
const split = (t, v, mod = '') => `<div class="split ${mod}"><div class="t reveal">${t}</div><div class="v reveal">${v}</div></div>`;
const facts = (items) => `<dl class="facts">${items.map(([a, b]) => `<div><dt>${a}</dt><dd>${b}</dd></div>`).join('')}</dl>`;
const partOf = (key, text) => `<div class="part"><p><b>Part of FastTrackStudio.</b> ${text}</p><a class="btn small" href="${APPS.fasttrackstudio.host}/">FastTrackStudio</a></div>`;
const getBlock = (key, title, lede) => sec('download', 'Get it', 1.2, 'band close', `
<div><h2>${title}</h2><p class="lede" style="margin-top:14px">${lede}</p></div>
${downloadBlock([key])}
${key === 'fasttrackstudio' ? '' : `<p class="body">Every app, every platform: <a href="${APPS.fasttrackstudio.host}/#download">fasttrackstudio.app</a>.</p>`}`);

// =========================================================================
// FastTrackStudio (the apex)
// =========================================================================
const apex = page('fasttrackstudio', {
  title: 'FastTrackStudio: plan the set, prep the gig, send the mix',
  desc: 'FastTrackStudio is where your team, setlists, notes and clients live. Session, Ignition and Signal pull the set from here. Download for macOS and Linux, or open it in your browser.',
  ogAlt: 'FastTrackStudio: a setlist overview for Sunday Morning',
  h1: 'Plan the set. Prep the gig. Send the mix.',
  lede: 'FastTrackStudio is where your team, your setlists and your clients meet. Session, Ignition and Signal pull the set from here, so the whole band plays the same plan.',
  hero: { visual: SHOTS.seOverview, phone: SHOTS.sePhoneOverview },
  sections: [
    sec('plan', 'Plan', 1.1, '', split(`
<h2>One plan everyone reads.</h2>
<p class="body">Build the lineup, order the set, assign the parts and write the notes once. People see their own part, the band sees the order, and the lighting and rig apps read the same set.</p>
${facts([['Teams and roles', 'Who is playing, and which part.'], ['Events and lineups', 'The date, the venue, call time and start time, and who is on.'], ['Setlists', 'The order, the sections, the keys, the notes.'], ['Shares', 'A setlist, a song or a single part, sent as a link.']])}`,
      `<div class="duo"><div>${SHOTS.seOverview}</div><div class="duop">${SHOTS.sePhoneOverview}</div></div>`, 'flip')),
    sec('prep', 'Prep', 1.1, 'band', split(`
<h2>Prepare with the song itself.</h2>
<p class="body">Every song carries its reference audio, played in sync with the chart and the lyrics, with your notes beside it. Learn the arrangement before rehearsal, and arrive knowing where the bridge lands.</p>
<p class="sub-ln"><a href="${APPS.session.host}/">Need the full multitracks and a mixer? That’s Session →</a></p>`, chartMock)),
    sec('review', 'Review', 1, '', split(`
<h2>Send a mix. Get an answer.</h2>
<p class="body">Clients listen in the browser, comment at the exact moment, and approve a version. You see every note against the timeline, then publish the next render for review.</p>`, reviewMock, 'flip')),
    sec('family', 'Family', 1, 'band', `
<div style="max-width:44rem;margin-bottom:32px"><h2>The other three pull from here.</h2><p class="lede" style="margin-top:14px">Teams, events and setlists live in FastTrackStudio, once. Each of the others opens the set you chose, and goes into its own work.</p></div>${hubMock}`),
    getBlock('fasttrackstudio', 'Get FastTrackStudio.', 'On your Mac, on Linux, on your phone, or in a browser tab. The same sign-in and the same set everywhere.').replace('data-strip="Get it"', 'data-strip="Download"'),
  ].join('\n'),
});

// =========================================================================
// Session
// =========================================================================
const modes = `<dl class="modes"><div><dt class="mono">Control</dt><dd>Drives the show and opens no audio device. Good for a phone or a tablet at the desk.</dd></div><div><dt class="mono">Synced</dt><dd>Plays each song’s reference and follows the show’s clock.</dd></div><div><dt class="mono">Follow</dt><dd>Follows Ableton’s transport.</dd></div><div><dt class="mono">Full</dt><dd>The whole engine, with the stems, on its own transport or leading the show.</dd></div></dl>`;
const session = page('session', {
  title: 'Session: full multitracks, mixer, editor, chart and lyrics',
  desc: 'Session plays your full multitracks with a mixer, an editor, and the chart and lyrics moving in time. It is the clock Ignition and Signal follow. macOS, Linux, iPhone, iPad and the browser.',
  ogAlt: 'Session’s editor showing sections, markers, tempo and key above seven tracks',
  h1: 'Every track, on one timeline.',
  lede: 'Session plays your full multitracks, with a mixer, an editor, and the chart and lyrics moving in time. It is the clock that Ignition and Signal follow.',
  hero: { visual: SHOTS.seEditor, phone: SHOTS.sePhoneOverview },
  sections: [
    sec('timeline', 'Timeline', 1.2, '', split(`
<h2>An editor that knows the song.</h2>
<p class="body">Sections, markers, the tempo map and the key sit above the tracks, so every edit lines up with bars and beats and not only with seconds.</p>
${facts([['Open a set', 'Its songs are a tap away. Session, Mixer, FX and Editor are one tab bar.'], ['Jump by section', 'Tap a section on the progress bar to go there. Drag to seek.'], ['Reference or stems', 'Synced plays each song’s reference. Full plays the stems.']])}`, SHOTS.seEditor.replace('Session · Editor', 'Editor'), 'wide')),
    sec('mixer', 'Mixer', 1, 'band', split(`
<h2>A mixer built for a set.</h2>
<p class="body">Faders, mute and solo, routing to a parent or the master, and an FX slot on every channel. Session mixes and routes; processing is Signal’s job, so a channel’s effects are Signal chains.</p>`, `<div style="max-width:540px;margin-inline:auto">${SHOTS.seMixer}</div>`, 'flip')),
    sec('chart', 'Chart', 1, '', split(`
<h2>The chart and the lyrics, in time.</h2>
<p class="body">The chart and lyrics follow the playhead, so the page is already where the band is. They are in Session and in FastTrackStudio, built from the same code, so what you prepped is what you play.</p>`, chartMock)),
    sec('modes', 'Modes', 1, 'band', split(`
<h2>Choose how this device takes part.</h2>
<p class="body">Each device picks how much of the engine it runs. A phone can steer the show while a Mac plays every stem.</p>`, modes, 'flip')),
    sec('family', 'Family', 1, '', `
<div style="max-width:44rem"><h2>The lights and the rig plug in here.</h2><p class="lede" style="margin-top:14px">Ignition plays its lighting against Session’s timeline. Signal loads inside Session like a plugin, as an insert on a track, or runs on its own machine and takes its patch changes from the same timeline.</p>
<p class="sub-ln"><a href="${APPS.ignition.host}/">Ignition →</a><a href="${APPS.signal.host}/">Signal →</a></p></div>
<div style="margin-top:28px">${partOf('session', 'Your teams, events and setlists live there. Session opens the set you chose.')}</div>`),
    getBlock('session', 'Get Session.', 'Full multitracks on your Mac or Linux box, a controller on your phone, or a tab in your browser.'),
  ].join('\n'),
});

// =========================================================================
// Ignition
// =========================================================================
const ignition = page('ignition', {
  title: 'Ignition: a lighting console that knows the song',
  desc: 'Ignition is lighting for live music: a busking console for your phone, a lighting timeline locked to the song, a tagged FX library and an MCP server so an assistant can program lights.',
  ogAlt: 'Ignition showing a lit 3D stage, the song’s sections and the transport',
  h1: 'Lights that know the song.',
  lede: 'Busk from your phone. Program the show against the song’s own timeline. Let an assistant write the looks through the MCP.',
  hero: { visual: SHOTS.igLooks, phone: SHOTS.igPhone },
  sections: [
    sec('busk', 'Busk', 1.1, '', split(`
<h2>A desk, shrunk to a phone.</h2>
<p class="body">Hit, build, fill, groove and ending under your thumb, an energy fader from chill to crazy, and a focus fader from dark to all. Flat near-black panels, amber the only lit colour, every state an LED.</p>
${facts([['Always in time', 'The song’s progress bar and transport sit under the desk, so you know where the band is.'], ['Looks by name', 'Pick a look by name, or leave it on Auto.']])}`, SHOTS.igPhone, 'narrow-v flip')),
    sec('timeline', 'Timeline', 1.1, 'band', split(`
<h2>Program against the timeline.</h2>
<p class="body">The lights follow the song’s own sections: verse, chorus, bridge. Seek anywhere and the lights are the show’s state at that point, not every hit replayed.</p>
<p class="sub-ln"><a href="${APPS.session.host}/">Follows Session’s clock, Ableton’s, or its own →</a></p>`, timelineMock)),
    sec('library', 'Library', 1.1, '', split(`
<h2>A library, not a pile of one-offs.</h2>
<p class="body">Effects, looks and colour presets live in a tagged library, named by what they do and versioned. A show says roles, sides and stage points, never a venue’s fixture names, so it moves from room to room.</p>`, SHOTS.igFx, 'flip')),
    sec('mcp', 'MCP', 1.1, 'band', split(`
<h2>Ask for the look.</h2>
<p class="body"><code class="mono">ignition mcp</code> is a real MCP server. Your assistant can read the library, open a song’s show and change it, and every change is one undo step.</p>`, mcpMock)),
    sec('output', 'Output', 1.1, '', `
<div style="max-width:44rem"><h2>From the desk to the rig.</h2><p class="lede" style="margin-top:14px">On the desktop, Ignition sends sACN, Art-Net or USB DMX. On an iPhone or iPad it sends sACN. In a browser it drives a lights machine over the lights link, so a tab on any laptop can run the show.</p></div>
<div style="margin-top:28px">${partOf('ignition', 'The set, its songs and its sections come from there. Ignition keeps the lighting layer.')}</div>`),
    getBlock('ignition', 'Get Ignition.', 'Run the desk on a Mac, on your phone, or from a tab in your browser.'),
  ].join('\n'),
});

// =========================================================================
// Signal
// =========================================================================
const signal = page('signal', {
  title: 'Signal: your rig, patched to the song',
  desc: 'Signal holds your profiles, patches and macros. It follows Session live: the song’s progress bar and chart while it plays, and patch changes fired at the right section or bar.',
  ogAlt: 'Signal’s ten big switches: Clean, Crunch, Drive, Lead, Ambient, Boost, Octave, Delay and Tap',
  h1: 'A rig that changes with the song.',
  lede: 'Signal holds your profiles, patches and macros, and it follows Session live: the song’s progress bar and chart while it plays, and your patch changes fired at the right section or bar.',
  hero: { visual: SHOTS.sgSwitches, phone: SHOTS.sgPhone },
  sections: [
    sec('follows', 'Follows', 1.3, '', split(`
<h2>It follows Session, bar by bar.</h2>
<p class="body">Signal carries the song’s progress bar and its chart, synced to Session’s transport, like Ignition does. You see where you are and what comes next, and at the section or bar you chose, the patch changes by itself.</p>
<p class="body">The chart is the same one Session and FastTrackStudio show. Signal displays it; you edit it there.</p>`, followMock, 'wide')),
    sec('switches', 'Switches', 1.1, '', split(`
<h2>Switches you can read from the back of the stage.</h2>
<p class="body">Ten big switches: Clean, Crunch, Drive, Lead and Ambient, with boost, octave, delay and tap tempo beside them. One tap changes the patch, and the colour tells you which you’re on.</p>`, SHOTS.sgSwitches.replace('Signal · Switches', 'Switches'), 'wide')),
    sec('macros', 'Macros', 1.1, 'band', split(`
<h2>Macros under your thumb.</h2>
<p class="body">Pre-comp, gain, drive, tone, mod, delay, space and width. One macro moves several parameters at once, so a single fader reshapes the sound.</p>`, SHOTS.sgMacros.replace('Signal · Macros', 'Macros'), 'flip wide')),
    sec('inside', 'In Session', 1.1, '', split(`
<h2>Loads like a plugin.</h2>
<p class="body">Inside Session, Signal is an insert on a track, with its state saved in the session. Or run it on its own machine next to the amp, and let Session control it. It is the same processing core either way, and either way it follows Session’s transport.</p>
<p class="sub-ln"><a href="${APPS.session.host}/">See Session →</a></p>`, insideMock)),
    sec('browser', 'Browser', 1, 'band', split(`
<h2>Try the rig in a tab.</h2>
<p class="body">Open the web app and tap Load, and the rig starts in the page’s own audio worklet. Until you load one, the browser is a controller for a rig somewhere else.</p>
<div class="cta"><a class="btn primary" href="/home"><span class="when-out">Open in browser</span><span class="when-in">Open app</span></a></div>`, `<div style="max-width:380px;margin-inline:auto">${SHOTS.sgPhone}</div>`, 'narrow-v flip')),
    sec('part', 'Family', 0.8, '', partOf('signal', 'Your set, its songs and their charts come from there.')),
    getBlock('signal', 'Get Signal.', 'On your Mac or Linux box, on your phone, or in a browser tab.'),
  ].join('\n'),
});

fs.mkdirSync(OUT, { recursive: true });
fs.writeFileSync(`${OUT}/fasttrackstudio.html`, apex);
fs.writeFileSync(`${OUT}/session.html`, session);
fs.writeFileSync(`${OUT}/ignition.html`, ignition);
fs.writeFileSync(`${OUT}/signal.html`, signal);
console.log('wrote 4 comps to', OUT);
