# Bass Channel

Open Cabinet and choose **Load pack…** to add a folder to the local microphone library. The folder name becomes the pack name. Use a different name for a revised pack so existing mixes still recall their original sound. Choose **Built-in** to return to the internal cabinet and custom response slots.

Move either microphone across the cone or away from the speaker. Each slot has its own level, pan, polarity and enable switch. **Advance** adds up to 64 samples of host delay compensation for aligning the insert with another path. Leave it at zero for normal playback.

The project stores the pack name, alignment and control settings. On another computer, load the same pack under the same name. If the pack or selected microphone is unavailable, the channel plays with the cabinet bypassed.

## Recording folders

For a prepared recording grid, select the folder containing `grid.cab`. For individual impulse responses, include a UTF-8 `pack.txt` with a single line such as

```
CAB1 48000 2 6 3
```

The numbers give the sample rate, microphone count (1–6), radial positions (6) and depths (3). Each microphone needs 18 mono WAV files of equal length, up to 4096 samples. Use the same gain reference and common time origin throughout. Name them `m00-d00-p00.wav` through `m01-d02-p05.wav` for two microphones. Count positions from centre to rim and depths from near to far. Each axis uses equal spacing. The loader prepares the grid at the playback rate.

On Linux the library lives in `$XDG_DATA_HOME/fts/cabinets`, normally `~/.local/share/fts/cabinets`. To use a pack when importing an enabled cabinet, put its name on one line in `default.txt` at the library root.

## Drive

**Dynamic drive** lets the two clipping stages respond to recent signal level and attack. The switch defaults off. Either drive mode works with or without the cabinet.
