# Rendering and bouncing: the Render window, and a render's numbers for agents

Session renders as REAPER does: **File › Render…** (⌘⌥R, Ctrl+Alt+R) opens
the Render window over the window.

## The window

![Rendering: the format line, the progress, the master's meter and the waveform as it's made](render/rendering.png)

![Finished: every file's numbers, a file per region](render/finished.png)

![A file's charts: its peaks, LUFS-M and LUFS-S over time, LUFS-I and the loudness range, its regions, the readout under the pointer](render/charts.png)

- **Setup:**
  - what's heard: the master mix, or a file for each selected track (every
    track when none is). A **stem** goes through the track's folders and the
    master, so the stems add up to the mix. A **track alone** is the track as it
    leaves its own fader, before its folder. **A mix per version** makes the
    whole mix once for each selected track, with the other selected ones
    muted: one song sung in three languages is three mixes from one press;
  - over what (the whole song, the time selection, a file per region, or
    **Start / end** in seconds for a precise excerpt). A whole song follows
    `=START` and `=END` markers where present. Silence is never trimmed automatically;
  - the format (16-, 24-, 32-bit PCM or 32-bit float WAV, 44.1 to 96 kHz,
    stereo or mono);
  - the level (as it is, −14 LUFS with a −1 dBTP ceiling, or peak −1 dBFS);
  - the name (`$project`, `$track`, `$tracknumber`, `$region`) and folder
    (`Renders`). A file already there is never written over: the next one is
    `Song (2).wav`, and the files of one render all get the same number.

  **Preset** keeps the form under a name (what's heard, over what, the rate
  and the format) on this computer; choosing one fills the form in.

  The renders kept beside the song are listed under **Past renders**; a
  press opens one as it was.
- **While it renders:**
  - the format line (`WAV: 24bit PCM, 48000Hz, 2ch, 2304kbps`);
  - a progress bar;
  - the master's meter, with its peak hold, red once anything went over
    full scale;
  - the waveform drawn as it's made, what clips in red;
  - Cancel, which leaves no file half written.
- **After:**
  - `Finished in 1:15 (8.2x realtime)`;
  - a table of every file: File, Length, Peak, Clips, max LUFS-M, max
    LUFS-S, LUFS-I, LRA. A press on a row (or ‹ ›) shows that file.
  - **Stats/Charts:** the file's peaks, momentary and short-term loudness
    over time, the integrated loudness and its range, its regions and
    markers (each shown or hidden), and a readout of time and values under
    the pointer.
  - Launch file, Open folder…, Media Explorer… (the Browser), Export page
    (the statistics as a page like REAPER's, beside the files, opened in
    the browser), Back to the setup, Close.
  - The two checkboxes: close the window, or go back to the setup, when a
    render finishes.

The numbers are EBU R128 / ITU-R BS.1770-4 (`dsp-core`'s `LoudnessMeter`,
the `ebur128` crate): momentary and short-term loudness read every 100 ms
for their loudest, integrated loudness gated, loudness range by EBU Tech
3342, true peak 4× oversampled. A file is measured as rendered, before it's
written in its sample type, as REAPER measures it: a 24-bit file whose mix
goes over full scale reads a peak over 0 dBFS and counts its clips, though
the file itself is clipped at full scale. Checked against EBU Tech 3341
and 3342 (`render-engine`'s `stats` tests) and against ffmpeg's `ebur128` on a
rendered song (LUFS-I −13.1 both, LRA 10.5 against 10.3, LRA low −19.1 both).

## A mix per version

Give each version its own track (**English**, **German**, **Instrumental**),
select them all and choose **A mix per version**. A version may be a folder
or a VCA: its children, or the tracks it leads, go with it, and tracks of
the same name are one version. Everything else is in every mix. The files
are named after the tracks. The song itself is not touched: its mutes are
as they were, during the render and after it.

## Print a track to a new one

Open a strip's menu and choose **Freeze or print…**, then **To a new
track**. The print is the track or bus as it leaves its fader, with its
effects and automation, on a new track beside it named `… print`. It
takes over the original's place in the mix: with **Mute the original** the
original is silent and the print is heard, without it the print waits
muted. One undo takes it all back. A bus whose send level is automated is
refused, as the print couldn't follow it.

## Render stems from the mixer

Select the output buses, open the menu on one of them and choose **Render
stems…**. On a strip outside the selection, this picks just that strip.
Check the names under **Mix and selected stems**. The default here is a
single pass at the project rate, with a stereo 32-bit float mix and a file
for each chosen bus.

To reconstruct the master input, include all audible outputs once, including
returns. Leave out the children of a bus you already picked. Line up the
files at unity. Master processing belongs on the sum. A subset of buses
only gives you that part of the mix.

## The mastering section

A song's **mastering section** is a chain of its own after the master's
fader: a limiter, an EQ, whatever the finished file gets and the mix doesn't.
It's saved with the song and is in nothing you hear or export until you say
so. Open it with **Mastering…** beside the master's loudness, or **More →
Mastering** on a phone.

- **Hear it**: **Mix | Master** beside the loudness, the switch on the
  phone's sheet, or `mastering.hear_mastering` / `mastering.swap_mastering`. It's played
  at the mix's loudness, turned down by as much as it is louder, so switching
  it on is never louder than the mix. A section that makes the song quieter is
  heard quieter. The dB it's turned down by is shown, and answered as
  `louder_db`. Every song opens as its mix. None of this is an edit.
- **Export it**: **Master: With mastering** in the Render window,
  `session bounce --mastering`, or `"mastering": true` in `listen.start_bounce`
  and `listen.render_mix`. It's at its own level then, not matched. The report
  says so (`mastering` of each song; `request.mastering` of a render). Without
  it, the file is the mix only, as before.
- Stems are always the mix's: with `"mastering": true` only the mix goes
  through it. Asked for stems alone, or for a song with nothing in its section,
  it's refused.
- Its effects are edited as any chain's, with the owner `"mastering"`:
  `effects.add_block` with `{"owner": "mastering", "layer": "Main", …}`.
- In a browser it's heard the same way once the page plays the song itself
  (Synced, Follow or Full; in Control it says so). A browser has no export of its own.
  A song played on another computer is switched there. The switch is on only
  while the section is what you hear: half on until the song has sounded for
  half a second, and it says so if nothing in the section can play there.
- A Session from before this (API before 1.86) can't open a song that has
  one, as a `.session` alone or in its folder with its history. It says the
  song was made with a newer Session and leaves the `.session` as it was.
  Take the section's effects out and save, and it opens there again.

## Bouncing a mix with its stems, or the whole set

In the setup, **Songs** picks this song or every song of the set being
played, and what's heard can be the mix with a stem for each of its buses.
Either of these is a *bounce*:

- One pass of a song makes its mix and all its stems, so they line up to
  the sample. Each set entry's explicit start and end take precedence over
  the song's markers. Without explicit bounds the song keeps its full
  duration, including silence. The mix and stems have the same length.
- A stem is a bus as it goes into the mix, before the master's own effects:
  the stems add up to what the master is given. A song's buses are its
  outermost tracks, or, where one mix bus holds everything, what's in it.
  A bus nothing was heard of gets no file, and is listed.
- It goes on past the song's end until it has rung out (under −90 dBFS), 10
  seconds at most.
- 24-bit or 32-bit float WAV at the project's own rate unless another is
  picked.
- A set's songs are numbered in its order (`03 Song.wav`, its stems in
  `03 Song - Stems/`). Songs that aren't open are read from their folders,
  and the open one can go on playing. A song that can't be made is said, and
  the others are still made.
- Nothing already in the folder is written over: a second bounce is
  `Song (2).wav`.

Its page has a row for each file: length, integrated loudness (LUFS-I),
true peak (dBTP) and clips. Cancel stops it; the song under way leaves no
files, and those already made stay.

From a shell, against the running app:

```sh
session bounce --stems
session bounce --set "Album" --stems --float --to ~/Bounces/album
session bounce "Song one" "Song two" --rate 44100
```

It follows the bounce to its end, prints the same table (`--json` for the
report) and exits with 0 only when every song was made.

## Kept with each render

A finished render's report is written beside its files, its first file's
name with `.render.json` (`Renders/Song.render.json`): every file's numbers
and its series over time, what reopening it draws. Export page writes
`Renders/Song.render.html` beside it.

## Audition an album

Choose **File › Render… › Album…** and select a setlist. Its song entries
are the running order. Drag a row or use its arrows. Drag a waveform
handle to change a boundary or fade. Drag the Gap label for spacing.
Enter or leaving a field saves a typed change. **Undo** and **Redo**
work while the page is open.

- Enter minutes:seconds or seconds for a boundary. Leave both fields
  blank for the song boundaries. **End at last sound** sets the end to
  the frame after the last nonzero sample at 24-bit PCM precision before
  entry fades and trim. **Hear last sound** previews it first.
  **Whole song** clears both fields. Silence stays unless you choose a boundary.
- Set either a gap or a crossfade into the next song in milliseconds.
  A crossfade overlaps the two tracks with complementary linear gains.
  The incoming song starts at the first frame of overlap. Individual
  fades stay inside each song's bounds. Matched A/B plays the song alone.
- **Open mix** opens the selected song in the mixer. Trim attenuates
  the mastered signal by up to 96 dB.
- Blank Drive and Ceiling keep the song’s master settings. Setting either
  adjusts the final mastering limiter in the render copy, adding one if
  needed. Use one fully wet limiter last on a serial master with a unity
  fader. Monitor matching is off in the render.
- **Prepare album** renders songs in batches sized for available resources.
  Finished songs can play individually while others render. **Refresh**
  reuses the unchanged songs, including after a reorder or spacing change.
  An edited mix needs refreshing before it can play again. A stereo hour
  at 48 kHz uses about 2.8 GB for the masters and continuous audio together,
  plus the running session and working buffers.
- Space plays or pauses. Click the waveform to seek inside the song or
  the time bar to seek across the prepared album. **Last 5 s → Next**
  starts just before the transition. The header measures the full sequence.
- Pick a reference WAV or drop it on the reference area. Drag across its
  waveform to set its cue point. **A/B** attenuates louder tracks to the
  quietest measured programme. The reference and comparison gain stay out
  of the album. Choose **Export masters…** and select the prepared album
  for delivery.

## For agents

The same data, through `session do` or the MCP server's `listen` set
(`listen_start_render`, …):

| Action | Answers |
|---|---|
| `listen.start_render` (a `render_mix`'s request) | the report as it starts; the render runs on |
| `listen.read_render [id] [series] [file]` | the report now: `phase` (running with its file, finished, failed, cancelled), `progress` 0 to 1, `elapsed_s`, `rendered_s`, the meter, every file's `stats` once written. `series: true` adds each file's peaks and loudness over time; `file` limits that to one |
| `listen.start_bounce` (`songs`: `"open"`, `"playing_set"`, `{"setlist": "Album"}` or `{"named": ["One", "Two"]}`; `mix`, `stems`, `buses`, `sample`, `sample_rate`, `tail_ms`, `tail_until_db`, `folder`, `change`, `versions`, `matched`) | the bounce's report as it starts; it runs on. `jobs.cancel_job` with its `job` stops it |
| `listen.read_bounce [id] [within]` | the report, once the bounce is over or `within` seconds have passed (`phase` is still `running`); at once without `within`: `phase`, `progress`, each song's files with `loudness` (integrated, true peak), `clips`, `silent` and `missing` buses, and `revision`, the step of the song's history that was exported (`edited_since: true` when the files have later edits too: a window's own, or a step still open) |
| `listen.cancel_render id` | whether it was running |
| `listen.list_renders` | this run's renders, newest first, then those kept beside the song (each with `saved`) |
| `listen.open_render path` | a kept report, as it was |
| `listen.export_render_page [id] [path]` | where the page was written |

An export is of the song as it is in the window when it's asked for, with a
history step still open in it too: undo or change anything as soon as
`start_bounce` has answered. Songs of a set that are only on disk are read
when their turn comes.

### Trial changes

`change` is a list of edits tried on a private copy of the song, which is
what's rendered: the same list `listen.compare` takes. `listen.start_bounce`,
`listen.render_mix` and `listen.start_render` have it. The song goes on
playing as it is, and its history has no step of it. It can hold mixer and
routing edits and, on a chain, `effects.add_block`, `remove_block`,
`move_block`, `bypass_block`, `set_block_parameter`, `set_block_wet` and
`edit_block`. An effect added is one of our own, without a file or a saved
state; anything else is refused before a file is made.

An export makes several `versions` of each song in one call, 16 at most, each
with a name of its own, its own file (`Song (Ceiling -3).wav`) and its own
figures in the report. One without a `change` is the song as it is; a `change`
beside `versions` is in all of them. A version's own `mastering` (`true` or
`false`) overrules the export's, so the plain mix and its masters come from one
call: `[{"name": "Mix"}, {"name": "Master", "mastering": true}]`.

`matched: true` (`--matched`) writes each version's mix once more, all as loud
as the quietest, to judge them by: `Song (Master) at -15.1 LUFS.wav`, next to
the real files, which stay as they are. Nothing is turned up. The report has
them as each song's `matched` (`path`, `gain_db`, `integrated_lufs`).

```sh
session bounce --versions '[
  {"name": "As it is"},
  {"name": "Ceiling -3", "change": [{"action": "effects.set_block_parameter",
    "owner": "master", "layer": "Main", "block": "7", "parameter": "ceiling", "value": -3}]}
]'
```

The report's songs each say their `version` and its `change`. To make the one
you like the song's, run that `change` as one undo step: its actions as the
`calls` of `batch` over MCP, or as they are in the shell:

```sh
session do batch --json '{"label": "Ceiling -3", "actions": [ … ]}'
```

A null test or a mix comparison polls `listen.read_render` (without
series: a few hundred bytes) until `phase` isn't `running`, then reads the
files' `stats`. One render runs at a time; a second is refused while one
does (`render_running`). `listen.render_mix` still renders and waits, for a
caller that wants the files and nothing else.

```sh
session do listen.start_render --json '{"request": {"range": {"range": "each_region"}}}'
session do listen.read_render
session do listen.start_bounce --json '{"songs": "playing_set", "stems": true}'
session do listen.read_bounce within=600
```
