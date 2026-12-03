# DMX frame goldens

What old Studio's lighting engine put on the wire, kept so the rewrite can be
measured against it (Ignition plan, issue 01: #866). Read with the
`light-frames` crate (`Golden::read`).

## out-of-the-black.frames.zz

Out of the Black (Royal Blood), the JT recital show, at Room 138 (CBU).

| | |
|---|---|
| Recorded by | old Studio `6985ad98f`, `ignition-viz`'s playback ticked headless: the example `features/lighting/shared/light-frames/old-studio/golden_frames.rs.txt` (old `cook_timeline` at 40 Hz, raw frames for every universe) |
| Command | in a worktree of old Studio at `6985ad98f`, copy the example into `crates/studio-connect/views/lighting/viz/examples/`, then from `crates/studio-engine/lighting`: `cargo run -p ignition-viz --example golden_frames -- data/venues/room138-cbu data/songs/jt-recital/out-of-the-black.json data/venues/room138-cbu/daslight/out-of-the-black.audio.json 159 <out>` |
| Inputs | `songs/jt-recital/out-of-the-black.json` (here packed as `.json.zz`), `library/jt-recital.json`, the venue `room138-cbu`, `profiles/ignition.ig-profile`, the audio plan `songs/jt-recital/out-of-the-black.audio.json` (warp markers only; no audio anywhere) |
| Clock | frame k is audio second k / 40; the song beat at that second is the warp markers' line plus 4 (`light_frames::AudioPlan::beat_at`); effects ran on song seconds at 159 bpm |
| Frames | 12,965 (324.125 s), universe 1 only, 512 bytes each: 6,638,080 bytes raw, sha256 `5f01db2d0afae3f7e925e8daac87e07af28411edef5d9d1f1aebf71fa8da7a93` |
| Stored | zlib (deflate) of the raw frames: 204,425 bytes |
| Deterministic | two runs byte-identical |
| Built in | 3 min 24 s from cold on airlock (M-series Mac mini); the recording takes 71 s (debug build) |

`out-of-the-black.cues.tsv`: each old cue's song beat, fade seconds and name,
as the recorder resolved them.
