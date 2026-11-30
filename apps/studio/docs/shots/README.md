# What the window looks like

Taken in an isolated Loft test session (`loft-dev --session studioapp`,
headless niri, 1600×1000, software Vulkan), never on a real desktop, with
`just studio /tmp/studio-demo/Demo` on a session folder of four named
tracks (Drums, Bass at −6 dB, Keys panned left, Vocals), four audio items
on generated WAVs, regions Intro and Verse 1, and markers Hit and Break.
The window is fullscreen (niri's fullscreen-window), 2026-11-30.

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
| `09-others-pointer.png` | Guest's pointer over the arrangement, drawn in You's window in Guest's colour. |

Still wrong when these were taken: the mixer's meters stay at rest (the
engine gives no level readings yet); a strip has no number for its gain;
the strips don't grow when the mixer is made taller; a panel moved to an
edge loses its tab strip; the other person's name label is hidden under
the ruler; with no sound card the engine renders on the window's thread,
and playing drops the window to about 19 fps.
