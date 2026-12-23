# Rehearsal charts

**Who.** A music director (a church's, a school's, a band leader) putting
together Thursday's rehearsal: five songs, a band of six to eight, each of
whom needs their own part in their key on their phone, tablet or on paper.
They may already plan in Planning Center. They don't need tracks.

**Done.** Every part the band needs has a link, and a musician who opens
one sees their part of the set (their charts, in their key, for their
instrument), in **under 10 minutes** for 5 songs. For the sender: "Shared ·
6 parts", the links copied. For each musician: their first chart on screen
**one step** from the link.

**App.** **Keyflow** (owner, 2026-12-15): an app of its own,
`apps/keyflow`, on the phone, iPad, desktop and the web at
keyflow.fasttrackstudio.app, and built into Session the way Signal is. It
does charts, chart setlists, transposing, parts and annotations, sharing a
part by link, and following live playback. It has no audio engine and
doesn't create or run sessions: it edits the same song document Session
plays. Lineups, teams and planning stay fasttrackstudio.app's; a set sent
from there arrives in Keyflow (below).

## Today (walked 2026-12-15)

**Since this walk** (2026-12-22): `apps/keyflow` is built, for the desktop,
a phone and the web. It lists the account's charts, makes and imports them,
and transposes one; it has no sets, no parts and no part links, so the
journey still stops at step 3. The walk hasn't been made again in it.

As walked: there was no `apps/keyflow`, and keyflow.fasttrackstudio.app
served the keyflow repository's site: a landing ("Chart Writing, Accelerated · Open
Source, No Account Required", [j2-06](shots/j2-06-keyflow-first-open.jpg)) and
an editor of **one chart** as text beside its engraving
([j2-08](shots/j2-08-keyflow-editor.jpg)).

| # | the person does | the screen | stuck? |
|---|---|---|---|
| 1 | opens keyflow.fasttrackstudio.app | the landing, Open the editor | |
| 2 | Open the editor | one blank chart ("Song Title - Artist Name / 4/4 #C 120bpm") as Keyflow text; Share (a link, SVG, PDF, the text), a display menu (As written · Letters · Numbers · Roman), zoom | to write a chart they must learn the Keyflow language; there is **no set, no song library, no parts, no transpose, no way to open a song** from their account or Session's |
| 3 | (wants five songs) | — | **dead end**: one chart at a time, nothing groups them; `/home` is "Not found" ([j2-07](shots/j2-07-keyflow-home.jpg)) |

Elsewhere, reached only by people who know the made-up library
(`?fixture`): Session's Chart tab draws a song's master rhythm chart with a
transport ([j2-02](shots/j2-02-chart-tab.jpg)); Teams lists a lineup
([j2-03](shots/j2-03-teams-tab.jpg)); the crates `part-charts` (which
charts and key each seat gets) and `setlist-send` (a link per person) exist
with no deployed screen. fasttrackstudio.app's own path stops at an org
wall ([j2-01](shots/j2-01-fts-open-in-browser.jpg)), and a share link that
isn't there is a blank "Session couldn't open: share link isn't there"
([j2-05](shots/j2-05-share-link-bad.jpg)).

**Then: blocked at step 3** (one chart, no set). Done never reached.

## The shortest path (designed)

**Sender, 7 steps.** Keyflow, signed out at first.

| # | screen | they do |
|---|---|---|
| 0 | Keyflow opens on its main UI, the **chart set list**, empty but for **Demo: Thursday rehearsal** (open, its first chart showing). Start here: **New chart set** · **Import from Planning Center** · "Got a link? Paste it" | press **New chart set** |
| 1 | a set named "Rehearsal, Thu Dec 17": "Add songs: search your library, paste a list, or write a new chart" | paste the five titles, press **Add** |
| 2 | each title matched to a song in their account (its chart from the song document Session also plays), the community library, or a new song with a blank master rhythm chart and a "Write it" button; each line shows its key | press a key to transpose a song when needed (not counted when unchanged); press **Parts** |
| 3 | "Who's playing?" the parts for a rehearsal band as toggles (Keys · Bass · Drums · Electric · Acoustic · Vocals), each showing what it gets (`part-charts`): "Bass · master rhythm + bass chart, in Ab" | toggle off the ones not needed (one step) |
| 4 | — | press **Share** |
| 5 | "Links need an account so they keep working" | **Sign in** (fts-auth: passkey or Google), back to the same screen |
| 6 | "Shared · 6 parts": a link per part, **Copy all** (names and links as one message for the group chat), each link's own Copy | press **Copy all** — **done (sender)** |

**Musician, 1 step.** A part link opens Keyflow (the app if installed,
keyflow.fasttrackstudio.app if not) as a guest on that part of the set:
the songs in order, the first chart in the part's key, **Download PDF**
(the set, one file) and **Add to my Keyflow** (asks for sign-in then). They
may change their own transpose and add annotations, kept on their device
until they sign in. When the band later plays with Session, the same chart
follows it ([Band member following the chart](band-member.md)).

**From Planning Center (5 steps).** Import from Planning Center → sign in →
Planning Center's OAuth → pick the service type → the plan arrives as a
chart set, its songs and keys matched by CCLI, its positions as parts →
**Share**.

**From fasttrackstudio.app.** A set planned there with a lineup sends each
person a part link that opens in Keyflow, as above; Keyflow is where every
part link lands.

**From a share link.** A colleague's chart set link opens in Keyflow as a
guest; **Use this set** copies it (sign-in then) and the path continues at
step 3.

## Automatic

- **Charts:** a song with a session gets its master rhythm chart from the
  song document; part charts per part, transposed for the instrument
  (`part-charts`); a Planning Center chord chart becomes a Keyflow draft,
  marked draft.
- **Keys:** the song's default key, or the plan's.
- **Parts:** a rehearsal band's parts, on by default, toggled in place.
- **Paper:** Download PDF is the part's whole set in order, sized for A4 or
  Letter by locale.
- **Writing:** a new chart opens on the song's sections and tempo when the
  song document has them, so "Write it" starts with bars, not a blank page.

## Empty states and hints

| where | empty | the button |
|---|---|---|
| chart set list (first use) | the demo set, and "A chart set is the songs for one rehearsal or service, each part's charts in its key" | **New chart set** |
| a set with no songs | "Search your library, paste a list, or import from Planning Center" | **Paste a list** · **Import** |
| a song with no chart | "No chart yet. Write one, or open the song in Session to make one from its session." | **Write it** |
| a revoked part link | "This link was turned off by the person who sent it." | — |

Hints, once each: "Each part gets its own charts, in its key" (step 3),
"Links work without an account or the app" (step 6).

## Integration test

`apps/keyflow/tests/integration.rs`, `onboarding::rehearsal_charts`,
`#[ignore = "integration: Keyflow headless on a fresh data folder, a fake Drive and issuer"]`.
It is built with `apps/keyflow` and ignored; every step in it is still a
`todo` naming the gap in its way.

- **Arrange:** a fresh data folder; `drive-access-fake` holding a small
  library (five songs, three with charts and sessions, two titles only); a
  fake issuer; `ManualClock` + `Executor`.
- **Act:** Keyflow headless at 1280×800; the sender's steps; then, as a
  second person on a fresh data folder at a phone's size, open the Bass link.
- **Assert:** six part links exist in the fake Drive; the Bass link shows
  song 1's bass chart in Ab with no sign-in; Download PDF yields 5 pages
  in set order.
- **Record:** sender steps (budget 7), musician steps (budget 1), time
  (budget 600 s, 3 s a step and 0.2 s a typed character).

## Gaps, ranked (each a small PR)

| # | gap | owner |
|---|---|---|
| 1 | ~~`apps/keyflow`: the app crate~~ built, web included; it opens on a list of charts. Left: opening on the chart set list (2) | Keyflow thread |
| 2 | chart sets: a set of songs from the account's library, opened, ordered, saved on the device and on sign-in in the vault | Keyflow thread |
| 3 | parts: the toggles and the per-part preview from `part-charts`, transpose per song | Keyflow thread |
| 4 | share a part by link; the part link opens Keyflow's guest view on that part | Keyflow thread |
| 5 | Download PDF of a part's set (engraver → printpdf) | Keyflow thread |
| 6 | paste a list of titles → songs matched or created | Keyflow thread |
| 7 | a new chart starts from the song document's sections and tempo | Keyflow thread |
| 8 | fasttrackstudio.app's sends (`setlist-send`) produce Keyflow part links | FastTrackStudio thread |
| 9 | Keyflow inside Session (Session's Chart tab becomes Keyflow, as Signal is a module of Session) | Session + Keyflow threads |
| 10 | the broken-link page: words and a way back | web thread |
| 11 | Session's More lists Ignition's lighting items: remove ("each app its own places") | Session thread |
| 12 | Planning Center connector (shared with live tracks #13) | FastTrackStudio thread |
| 13 | Keyflow's window in a headless harness with a `ManualClock`, for the test | Keyflow thread |

**Top 5:** 2, 3, 4, 5, 6.
