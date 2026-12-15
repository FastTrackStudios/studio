# Rehearsal charts

**Who.** A music director (a church's, a school's, a band leader) putting
together Thursday's rehearsal: five songs, a lineup of eight people, each of
whom needs their own chart in their key on their phone, tablet or on paper.
Charts are Keyflow charts; the master rhythm chart is made from the session,
part charts from the seats. They may already plan in Planning Center.

**Done.** Every musician on the lineup has opened their own part of the
set from a link (charts in their key for their instrument, the reference to
play along), in **under 10 minutes** for 5 songs and 8 people. For the
sender: the moment the lineup shows "Sent · 8 links". For each musician: the
first chart on their screen, in **one step** from the link.

**App.** fasttrackstudio.app (the hub: setlists, lineups, sends,
`setlist-planner`, `setlist-send`, `part-charts`); charts drawn by the same
crates as Session's Chart tab.

## Today (walked 2026-12-15)

| # | the person does | the screen | stuck? |
|---|---|---|---|
| 1 | opens fasttrackstudio.app → Open Studio | the old Studio site ([j1-06](shots/j1-06-fts-home.jpg)) | the hub at `app.fasttrackstudio.app` is an empty page |
| 2 | Open in browser | "This Drive is for its orgs' members" ([j2-01](shots/j2-01-fts-open-in-browser.jpg)) | **dead end** without an org |

What exists, reached only through Session's `?fixture`: the Chart tab
draws the master rhythm chart ([j2-02](shots/j2-02-chart-tab.jpg)); Teams
lists a lineup with **Add people** ([j2-03](shots/j2-03-teams-tab.jpg)); More
lists Session, Mixer and Ignition's lighting pages in a set's More sheet
([j2-04](shots/j2-04-more.jpg)) — Ignition's items in Session's menu, against
"each app its own places". `setlist-send` (a link per person) and
`part-charts` (which charts, which key) exist as crates; no deployed screen
sends. A share link that isn't there says "Session couldn't open: share link
isn't there" on a blank page ([j2-05](shots/j2-05-share-link-bad.jpg)); a
musician's part link opens in Session, not in the hub.

**Today: blocked at step 2.** Done never reached.

## The shortest path (designed)

**Sender, 7 steps.** fasttrackstudio.app, signed out at first.

| # | screen | they do |
|---|---|---|
| 0 | the setlist list, empty, with **Demo: Thursday rehearsal** beside it. The empty list asks the one question the hub needs: "What's this set for?" **A service with tracks** · **A rehearsal with charts** · **A gig** (or pre-picked from `?for=rehearsal`) | press **A rehearsal with charts** |
| 1 | a new set, named "Rehearsal, Thu Dec 17", with an empty song list: "Add songs from your library, paste a list, or import from Planning Center" | paste the five titles (one per line), press **Add** |
| 2 | each title matched to a song in their library, the community library, or created as a new song with a blank chart; each line shows what was found and its key | press **Keys** on a song to change it if needed (not counted when unchanged); press **Next: people** |
| 3 | the lineup, with seats for a rehearsal band (Keys, Bass, Drums, Electric, Acoustic, Vocals ×3) | type each person's name or email in their seat (counted as one step: the table is one form) |
| 4 | each seat shows what it will get (from `part-charts`): "Bass · master rhythm in Ab, bass chart in Ab"; a song without a Keyflow chart says "chart from the session" or "no chart: they'll see the lyrics" | press **Send** |
| 5 | "Sending needs an account so the links keep working" | **Sign in** (passkey or Google), back to the same screen |
| 6 | "Sent · 8 links": by email to the ones with emails, and each link shown to copy for the ones without (a group chat) | copy the group's message (all eight links with names) — **done (sender)** |

**Musician, 1 step.** The link opens their part, signed out, in the hub's
guest view: the set's songs in order, the first one's chart in their key,
the reference player under it, **Download my charts** (one PDF, or one per
song). Done is their first chart on screen; downloading is a second, optional
step. No app install, no sign-in; "Add to my library" is offered after.

**From Planning Center (5 steps).** Connect (signed in, OAuth) → pick the
service type → the plan for Thursday arrives as a set with its songs, keys
and the people scheduled in their positions (seats mapped once) → check
what each seat gets → **Send**.

**From a share link.** A colleague's set link opens the set as a guest;
**Use this set** copies it (asks for sign-in), and the path continues at
step 3.

## Automatic

- **Charts:** a song with a session gets its master rhythm chart from it
  (Session's existing path); part charts per seat transposed for the
  instrument (`part-charts`); a song with only a Planning Center chord chart
  gets a Keyflow draft from it, marked draft.
- **Keys:** the song's default key, or the plan's key from Planning Center.
- **Seats:** a rehearsal template, edited in place; a person matched by
  email to their account, so their links also show up in their own app.
- **Paper:** each musician's Download my charts is one PDF in set order,
  laid out for A4/Letter by the reader's locale.

## Empty states and hints

| where | empty | the button |
|---|---|---|
| setlist list (first use) | "What's this set for?" (the three purposes) and the demo set | the three choices |
| a set with no songs | "Add songs from your library, paste a list, or import from Planning Center" | **Paste a list** · **Import** |
| a seat with nobody | "Who plays Bass?" | the name field |
| a song with no chart | "No chart yet: they'll see the lyrics. Write one in Keyflow or open it in Session to make one from the session." | **Write chart** |
| a musician's link that was revoked | "This link was turned off by the person who sent it." | — |

Hints, once each: "Each person gets only their part, in their key"
(on step 4), "Links work without an account" (step 6).

## Integration test

`apps/fasttrackstudio/tests/integration.rs`, `onboarding::rehearsal_charts`,
`#[ignore = "integration: the hub's pages headless on a fresh account, a fake Drive and issuer"]`.

- **Arrange:** a fresh data folder, `drive-access-fake` holding a small
  library (five songs, three with Keyflow charts and sessions, two titles
  only), a fake issuer, `ManualClock` + `Executor`.
- **Act:** the hub's pages headless (the same Dioxus components as the web
  build, in the native headless window, until the hub has its own harness);
  the sender's steps; then, as a second person with a fresh data folder,
  open one musician's link.
- **Assert:** eight part links exist in the fake Drive, each naming one
  person and their seats; opening the bassist's link shows song 1's bass
  chart in Ab with no sign-in; Download my charts yields a PDF of 5 pages in
  set order.
- **Record:** sender steps (budget 7), musician steps (budget 1), time
  (budget 600 s for the sender at 3 s a step plus typing modelled at 0.2 s a
  character).

## Gaps, ranked (each a small PR)

| # | gap | owner |
|---|---|---|
| 1 | deploy the hub at `app.fasttrackstudio.app` (it's an empty page) and point the landing's Open at it, not the old Studio site | FastTrackStudio thread + infra |
| 2 | the hub opens signed out on its setlist list with the demo set, no org wall | FastTrackStudio thread |
| 3 | a musician's part link opens in the hub's guest view (not Session), with their first chart | FastTrackStudio thread |
| 4 | the Send step: `setlist-send` wired to a lineup screen, links listed to copy | FastTrackStudio thread |
| 5 | Download my charts: one PDF per musician in set order (engraver → printpdf) | FastTrackStudio thread |
| 6 | "What's this set for?" in the empty setlist list, stored as the set's purpose | FastTrackStudio thread |
| 7 | paste a list of titles → songs matched or created | FastTrackStudio thread |
| 8 | per-seat preview from `part-charts` before sending | FastTrackStudio thread |
| 9 | the broken-link page: words, and a way back | web thread |
| 10 | Session's More shows Ignition's lighting items: remove ("each app its own places") | Session thread |
| 11 | Planning Center connector (shared with live tracks #13) | FastTrackStudio thread |
| 12 | the hub's pages in the native headless harness, for the test | FastTrackStudio thread |

**Top 5:** 1, 2, 3, 4, 5.
