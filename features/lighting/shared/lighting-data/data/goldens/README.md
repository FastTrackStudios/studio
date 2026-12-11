# DMX frame goldens

What old Studio's lighting engine put on the wire, kept so the rewrite can be
measured against it (Ignition plan, issue 01: #866). Read with the
`light-frames` crate (`Golden::read`).

## out-of-the-black.frames.zz

Out of the Black (Royal Blood), the JT recital show at Room 138 (CBU): the
recital version, generated from the song's stems on voyager (commit
`f2941105`, branch `feat/no-issue-ignition-recital-show`, on main `1dcad370`;
never pushed). It replaced the earlier show (old Studio `6985ad98f`, sha256
`5f01db2d…`) on 2026-12-03.

| | |
|---|---|
| Recorded by | old Studio at `1dcad370` with `f2941105` applied, `ignition-viz`'s playback ticked headless: the example `features/lighting/shared/light-frames/old-studio/golden_frames.rs.txt` (old `cook_timeline` at 40 Hz, raw frames for every universe) |
| Command | in a worktree of old Studio at `1dcad370` with that commit applied (`git format-patch -1 f2941105` from voyager's `/Volumes/dev-drive/wt/studio-parity-6985ad98f`, then `git am`), copy the example into `crates/studio-connect/views/lighting/viz/examples/`, then from `crates/studio-engine/lighting`: `cargo run -p ignition-viz --example golden_frames -- data/venues/room138-cbu data/songs/jt-recital/out-of-the-black.json data/venues/room138-cbu/daslight/out-of-the-black.audio.json 159 <out>` |
| Inputs | `songs/jt-recital/out-of-the-black.json` (here packed as `.json.zz`; 65 cues, 1,197 hits), `library/jt-recital.json`, the venue `room138-cbu` (RockStrips as 8 sections, lamp 1 at the top), `profiles/ignition.ig-profile`, the audio plan `songs/jt-recital/out-of-the-black.audio.json` (warp markers only; no audio anywhere) |
| Engine fixes in it | a trigger exactly at a locate fires on the first forward move; a hit's colour deltas clamp before the colour solve and a raw white reaches the wire; a hit on a fixture's emitters is what it shows while it rings (the cue's colour isn't solved over it) |
| Clock | frame k is audio second k / 40; the song beat at that second is the warp markers' line plus 4 (`light_frames::AudioPlan::beat_at`); effects ran on song seconds at 159 bpm |
| Frames | 12,965 (324.125 s), universe 1 only, 512 bytes each: 6,638,080 bytes raw, sha256 `3e49b40dd094234d8c89c39b3c860e9f211cc7d727c637a552f0e53e199aae11` |
| Stored | zlib (deflate) of the raw frames: 280,044 bytes |
| Deterministic | not re-checked for this recording (the earlier show's two runs were byte-identical, through the same recorder) |

`out-of-the-black.cues.tsv`: each old cue's song beat, fade seconds and name,
as the recorder resolved them.
