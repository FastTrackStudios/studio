# Live tracks for church

**Who.** The person who runs tracks for their church's worship team: a
volunteer or a worship leader, comfortable with a laptop and an audio
interface, maybe coming from Ableton or Playback. Sunday's songs come from
Planning Center, or from a folder of multitracks they bought. They have an
evening, not a weekend.

**Done.**

1. **First song:** one of their own songs plays with its tracks and a click
   in their ears, in **under 5 minutes** from the first open.
2. **The set:** Sunday's songs, in order, with keys, saved to their account
   (so the iPad on stage has it), in **under 15 minutes**.

**App.** Session for playing; fasttrackstudio.app for the set's planning
(Session loads the set it's handed and never plans it, `docs/apps.md`).

## Today (walked 2026-12-15)

From a fresh browser profile, the deployed sites. Shots in `shots/`.

| # | the person does | the screen | stuck? |
|---|---|---|---|
| 1 | opens fasttrackstudio.app | the family landing ([j1-01](shots/j1-01-fts-landing.jpg)); "Open Studio" goes to `/home` | |
| 2 | Open Studio | the old combined Studio's site, title "Studio" ([j1-06](shots/j1-06-fts-home.jpg)); "Open in browser" | the hub (`app.fasttrackstudio.app`) is an empty page ([j1-02](shots/j1-02-fts-app-root.jpg)) |
| 3 | Open in browser | "This Drive is for its orgs' members. Sign in…" | **dead end** without an account; "Drive" and "org" are words they don't have |
| 3′ | (or) session.fasttrackstudio.app → Open Session | "Sign in to open your setlists." and one button ([j1-05](shots/j1-05-session-home.jpg)) | **dead end** without an account |
| 4–8 | Sign in → Create one → email, password → confirm | fts-auth's page ([j1-07](shots/j1-07-signin.jpg)); it offers "Continue as a guest", which the app then can't use | |
| 9 | back in Session | an account with no org and no sets: nothing to open, no New setlist, no way to bring stems in | **dead end** |

The working path exists only for someone who knows it: `/demo` (a shared
recital, resets every 5 minutes, [j1-08](shots/j1-08-session-demo.jpg)) or
`?fixture` (a made-up Sunday set, [j1-09](shots/j1-09-session-fixture.jpg)),
then **Open Session** (the round button), then the mode switch from
Control to **Full** (Control, the default, makes no sound), then play. 4
steps, each needing knowledge they don't have. The Session view shows no
transport on the arrangement at 1280×800 ([j1-11](shots/j1-11-session-view.jpg));
the Chart tab has one ([j2-02](shots/j2-02-chart-tab.jpg)). Setlists has no
"New setlist" ([j1-10](shots/j1-10-setlists.jpg)).

On the desktop (read from the code, not walked): Session opens a new empty
"Untitled" session ready for **+ Track** (`launch::session_to_open`). There
is no "drop a folder of stems" import, no tempo found from the stems
(`tempo-detect` exists, nothing calls it on an import), and the click comes
from the guide, which needs sections and a tempo map first.

**Today: blocked at step 3** (9 with a new account). Done never reached.

## The shortest path (designed)

**First song, 4 steps.**

| # | screen | they do |
|---|---|---|
| 0 | Session opens on **Demo song**: a short worship song, 6 tracks and click, the transport under the arrangement, **Play here** selected because an output was found. Start here: **Add your own song** · **Import from Planning Center** | (nothing: they may press Play and hear it) |
| 1 | | press **Add your own song** |
| 2 | a drop zone over the arrangement: "Drop a song's folder of stems, or choose it" (the OS picker on iPad) | drop the folder |
| 3 | the song opens as it imports: one track per stem, named and coloured from the file names (`Click`, `Guide`, `Drums`…), the click track found and muted (our click replaces it), tempo and key found from the stems and shown in one card: "**72 bpm · Ab · 6/8** — right?" with each editable | press **Looks right** |
| 4 | the guide (click, count-in, section cues) generated; sections from the guide track's spoken cues or from the stems' energy, labelled; the cursor at the count-in | press **Play** — **done 1** |

**The set, 5 more.**

| # | screen | they do |
|---|---|---|
| 5 | the song plays; a hint above the song's name: "Add Sunday's other songs the same way, then make them a set" | add 4 more songs (steps 1–4 each, the card skipped when the stems' tempo agrees with a click track) |
| 6 | Start here now says **Make a set from these songs** | press it |
| 7 | the set drawer: the songs in the order added, keys from step 3, a date (next Sunday), a name ("Sunday, Dec 20") | drag to reorder, press **Save** |
| 8 | "Save to your account to have it on the iPad on stage" | **Sign in** (fts-auth, a passkey or Google, back to the same place) |
| 9 | "Saved · Sunday, Dec 20 · 5 songs · on every device you sign in on"; stems upload to the storage servers in the background with a quiet progress line | — **done 2** |

**From Planning Center instead (6 steps to done 2).** Start here ▸ Import
from Planning Center → sign in to fts-auth (needed: the connection is the
org's) → Planning Center's OAuth → pick the service type → the next plans
appear as sets in fasttrackstudio.app with their songs matched by CCLI
(`docs/proposals/community-library.md`, "Planning Center mapping") → **Open
in Session**. Songs with no stems yet show "Add stems" in the set; each is
steps 2–4 above.

**From a share link.** A teammate's set link opens in fasttrackstudio.app
as a guest (the set, its songs, keys, references playing); **Open in
Session** opens it in Session, streaming each song's multitracks from the
storage servers under the link's grant. Done 1 in 2 steps (Open in Session,
Play).

## Automatic

- **Output:** the default audio device, its first two outputs; click and
  guide on outputs 3-4 when the interface has them ("Click to 3-4 — change"
  in the transport's output menu). Asked only with two interfaces.
- **Mode:** Play here (Full) when an output exists; Silent remote only
  when Session was opened by a Follow link.
- **Import:** stems named by file (a table of common names: click, guide,
  cues, drums, perc, bass, keys, synth, gtr, vox, bgv, pad), grouped into
  the template's folders (Drums, Bass, Guitars, Keys, Vocals), coloured by
  group; the click stem detected (a periodic transient track), muted and
  used to confirm the tempo; tempo from `tempo-detect`; key from the
  harmonic stems; sections from a guide stem's speech or the energy curve.
- **MIDI:** a foot controller found is mapped to Play/Stop and Next song.
- **Demo:** "Demo song" is removed with one press once two songs of their
  own exist (offered, not done).

## Empty states and hints

| where | empty, first use | the button |
|---|---|---|
| the arrangement with no tracks (not the first run: they removed the demo) | "Drop a song's stems here, or choose a folder" | **Choose folder** |
| Open ▾ with no recent sessions | "Songs you open appear here" | **Add your own song** |
| the set drawer with no songs | "A set is the songs for one service, in order" | **Add songs** · **Import from Planning Center** |

Hints, once each: the mode switch ("**Play here** plays the tracks on this
computer"), the click output ("Click and cues go to 3-4 so the audience
doesn't hear them"), Save to account (above).

## Integration test

`apps/session/tests/integration.rs`, `onboarding::live_tracks_for_church`,
`#[ignore = "integration: the Session app headless on a fresh data folder, a fake sound card and Drive"]`.

- **Arrange:** an empty temp data folder; a stems folder written by the test
  (6 WAVs synthesised at 72 bpm, one a click); `drive-access-fake`; a fake
  issuer; a fake sound card with 4 outputs; `ManualClock` + `Executor`
  seeded.
- **Act:** open Session headless at 1280×800; the steps above by what is on
  screen (`data-start-here`, the drop zone, the tempo card, the transport's
  Play).
- **Assert done 1:** the engine plays the song (the playhead moves on the
  `ManualClock`), audio from every stem track reaches outputs 1-2, the
  click reaches 3-4 on each beat at 72 bpm.
- **Assert done 2:** the fake Drive holds a setlist of the 5 songs in order
  with their keys, under the signed-in account's vault.
- **Record:** steps (budget 4 to done 1, 9 to done 2 plus 4×3 for the
  other songs) and time (budget 300 s and 900 s on the clock, the
  person's reading time modelled as 3 s a step).

## Gaps, ranked (each a small PR)

| # | gap | owner |
|---|---|---|
| 1 | `/home` signed out shows a sign-in wall: open Session on the demo song instead, sign-in in the account menu | web thread |
| 2 | Session's web build lands on the Overview: open into the Session view ("No launchers") | Session thread |
| 3 | the Session view has no transport at desktop width: put Play, the song and the time under the arrangement | Session thread |
| 4 | mode switch defaults to Control and speaks jargon: default to Play here when an output exists, rename the four | Session thread |
| 5 | **Add your own song:** drop a folder of stems → tracks named, grouped and coloured (import only, no detection) | Session thread |
| 6 | the import's tempo and key card, from `tempo-detect` and the click stem | Session thread |
| 7 | the guide generated on import (sections from the click/guide stems; one "Song" section when none) | Session thread |
| 8 | the demo song as a real song in the app's library, playable offline, removable | Session thread + content |
| 9 | `features/ui/first-run`: Start here card, hints, `first_purpose`, seen-state (shared by all four apps) | shell/ui thread |
| 10 | "Make a set from these songs" in Session → a set saved through fasttrackstudio.app's setlist API (Session doesn't plan; it hands off) | FastTrackStudio thread |
| 11 | sign-in that moves device-local songs and sets into the account on first sign-in | Drive/auth (architect) thread |
| 12 | stems uploaded to the storage servers in the background after the first play | Drive thread |
| 13 | Planning Center connector (OAuth, plans → sets, CCLI matching) | FastTrackStudio thread (VPS integration) |
| 14 | `Harness` takes a `ClockRef` and a data folder; a fake sound card output the test can read | Session thread (`apps/studio`) |

**Top 5:** 1, 2, 3, 4, 5.
