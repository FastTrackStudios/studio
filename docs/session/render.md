# Rendering: the Render window, and a render's numbers for agents

Session renders as REAPER does: **File › Render…** (⌘⌥R, Ctrl+Alt+R) opens
the Render window over the window.

## The window

![Rendering: the format line, the progress, the master's meter and the waveform as it's made](render/rendering.png)

![Finished: every file's numbers, a file per region](render/finished.png)

![A file's charts: its peaks, LUFS-M and LUFS-S over time, LUFS-I and the loudness range, its regions, the readout under the pointer](render/charts.png)

- **Setup:**
  - what's heard (the master mix, or a stem for each selected track, every
    track when none is);
  - over what (the whole song, the time selection, a file per region);
  - the format (16-, 24-, 32-bit PCM or 32-bit float WAV, 44.1 to 96 kHz,
    stereo or mono);
  - the level (as it is, −14 LUFS with a −1 dBTP ceiling, or peak −1 dBFS);
  - the name (`$project`, `$track`, `$tracknumber`, `$region`) and folder
    (`Renders`).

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
    LUFS-S, LUFS-I, LRA. A press on a row (or ‹ ›, or ↑ ↓) shows that file.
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

## Kept with each render

A finished render's report is written beside its files, its first file's
name with `.render.json` (`Renders/Song.render.json`): every file's numbers
and its series over time, what reopening it draws. Export page writes
`Renders/Song.render.html` beside it.

## For agents

The same data, through `session do` or the MCP server's `listen` set
(`listen_start_render`, …):

| Action | Answers |
|---|---|
| `listen.start_render` (a `render_mix`'s request) | the report as it starts; the render runs on |
| `listen.read_render [id] [series] [file]` | the report now: `phase` (running with its file, finished, failed, cancelled), `progress` 0 to 1, `elapsed_s`, `rendered_s`, the meter, every file's `stats` once written. `series: true` adds each file's peaks and loudness over time; `file` limits that to one |
| `listen.cancel_render id` | whether it was running |
| `listen.list_renders` | this run's renders, newest first, then those kept beside the song (each with `saved`) |
| `listen.open_render path` | a kept report, as it was |
| `listen.export_render_page [id] [path]` | where the page was written |

A null test or a mix comparison polls `listen.read_render` (without
series: a few hundred bytes) until `phase` isn't `running`, then reads the
files' `stats`. One render runs at a time; a second is refused while one
does (`render_running`). `listen.render_mix` still renders and waits, for a
caller that wants the files and nothing else.

```sh
session do listen.start_render --json '{"request": {"range": {"range": "each_region"}}}'
session do listen.read_render
```
