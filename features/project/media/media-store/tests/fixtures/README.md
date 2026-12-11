# Audio fixtures

Half a second, stereo: 440 Hz at 0.5 on the left, 660 Hz at 0.25 on the
right. Made with FFmpeg 9.0.2 (macOS, Homebrew) from its `aevalsrc` source:

```sh
SRC='aevalsrc=0.5*sin(2*PI*440*t)|0.25*sin(2*PI*660*t):s=48000:d=0.5'
ffmpeg -f lavfi -i "$SRC" -c:a flac -sample_fmt s16 tone.flac
ffmpeg -f lavfi -i "aevalsrc=0.5*sin(2*PI*440*t)|0.25*sin(2*PI*660*t):s=44100:d=0.5" -c:a flac -sample_fmt s16 tone-44100.flac
ffmpeg -f lavfi -i "$SRC" -c:a vorbis -strict -2 -b:a 96k tone.ogg
ffmpeg -f lavfi -i "$SRC" -c:a libmp3lame -b:a 128k tone.mp3
ffmpeg -f lavfi -i "$SRC" -c:a aac -b:a 128k tone.m4a
ffmpeg -f lavfi -i "$SRC" -c:a pcm_s16be tone.aiff
```

WAV variants (16-bit, 24-bit, float, a `bext` chunk) are written by the
tests themselves (`tests/formats.rs`).

What the encoders did, as FFmpeg's own decoder hears it too:

- `tone.ogg` (FFmpeg's native Vorbis encoder: no libvorbis in this
  build) decodes to 24,576 frames; its last granule says 24,000, and the
  store trims to it.
- `tone.mp3` (LAME, 128 kb/s) comes out 0.45 dB quiet: RMS 0.3361 in the
  middle of the left channel, against 0.3536.
- `tone.m4a` (FFmpeg's AAC) keeps its priming and padding: symphonia
  reads no MP4 edit list.
