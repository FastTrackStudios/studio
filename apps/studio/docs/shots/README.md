# What the window looks like

Taken in an isolated Loft test session (`loft-dev --session studioapp`,
headless niri, 1600×1000, software Vulkan), never on a real desktop, with
`just studio /tmp/studio-demo/Demo` on a session folder of four named
tracks (Drums, Bass at −6 dB, Keys panned left, Vocals), four audio items
on generated WAVs, regions Intro and Verse 1, and markers Hit and Break.
The window is fullscreen (niri's fullscreen-window), 2026-11-30.

To take them again: `apps/studio/docs/look.sh start` (or `start 2` for two
people side by side, each fullscreen on half), `look.sh run <folder>` (add
`--people 2`), `look.sh shot out.png --max 1000`, `look.sh input …` to
click and drag, `look.sh stop`. It never touches a real desktop.

| Shot | Shows |
|---|---|
| `01-edit-screenset.png` | The window opens on the Edit screenset: the arrangement (track names, bar numbers 1–7, the regions and markers, each item named by its media) over the mixer (a strip for every track, named, with its dB scale; Bass's fader lower at −6 dB). 57 fps on the bottom line. |
| `02-tab-menu.png` | The Arrangement tab's menu: move to an edge or the centre, float, hide tabs, open another, maximise, close. |
| `03-split-dragged.png` | The split between the arrangement and the mixer dragged up. The mixer's strips stay their first height (see below). |
| `04-transport-screenset.png` | Ctrl+2: the Transport screenset, the same under the transport's buttons. |
| `05-playing.png` | Play pressed: the button says Pause and the playhead is about 4 s in. |
| `06-fader-before.png`, `06-fader-dragged.png` | Bass's fader dragged up from −6 dB. |
| `07-two-people.png` | `--people 2`: You's window and Guest's (an app-shell pop-out), one project. |
| `08-mute-in-both.png` | Drums muted in Guest's mixer (left) is muted in You's (right). |
| `10-split-two-people.png` | Two people side by side, each fullscreen on half the screen (`look.sh start 2`): Drums muted by one is muted in both. The track panel's arm buttons draw as a checker pattern (the icon's SVG; usvg warns of a rect with no height). |
| `11-collaborate-pointers.png` | The Collaborate screenset (Ctrl+3; what `--people 2` opens on): a thin track panel and more timeline. Guest's pointer in You's window, labelled "Guest · Vocals": the time and the track Guest is pointing at, scroll honoured. |
| `12-space-plays.png` | Space pressed in You's window (the default profile, through the key-bindings contract): the bottom line says `<space> → Play / Stop` and the playhead stands at bar 2 in both windows (one engine). |
| `13-progress-stopped.png` | The Transport screenset (`--screenset 2`) on `reference/6985ad98f/sessions/arrangements/arrangements.RPP` with its three regions given colours (a scratch copy), stopped at 0: the progress bar over the buttons. Intro, Verse 1 and Chorus 1 as spans of the song in their colours, all under the dark "still to play" overlay; the 4/4 card over its start and 120 bpm under it; the line "Intro … next: Verse 1"; the section bar in the intro's colour with its one bar line (two 2-second bars). |
| `14-progress-playing.png` | The same, Play pressed, about 5 s in: the bar is lit up to 31% (5 of 16 s), the line says "Verse 1 … next: Chorus 1", the section bar is green, an eighth filled (1 of 8 s), its four bars marked; the arrangement's playhead at bar 3½ agrees. |
| `09-others-pointer.png` | Guest's pointer over the arrangement, drawn in You's window in Guest's colour. |

Still wrong when 13 and 14 were taken (2026-12-01): the regions were given
REAPER colours (`0x01BBGGRR`) and the import drew them as `0xRRGGBB`
(meant red, drawn blue: in the ruler too, so it's the import, not the bar);
the bottom line read "0 fps … 1 renders/s" in both shots, six seconds
apart, while the bar and the playhead moved (not looked into).

Still wrong when these were taken: the mixer's meters stay at rest (the
engine gives no level readings yet); a strip has no number for its gain;
the strips don't grow when the mixer is made taller; a panel moved to an
edge loses its tab strip; the track panel's arm buttons draw as a checker
pattern; with no sound card the engine renders on the window's thread,
and playing drops the window to about 19 fps.
