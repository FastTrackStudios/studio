# signal/clap

**Signal as a CLAP plug-in** (package `signal-clap`): what Session loads on a track. Session doesn't compile Signal in (owner, 2026-12-19). Today it plays Signal's sampler; the rig's chain joins it later.

- It plays its track's timeline ahead of the transport through `com.fasttrackstudio.timeline-notes.draft/1`: each legato transition starts early by its own lead and lands on the grid, with no latency. Live input plays the patch's live version. The contract is [`docs/specs/clap-timeline-notes.md`](../../../docs/specs/clap-timeline-notes.md).
- The patch it plays is named in its saved state, else by `SIGNAL_CLAP_PATCH` (`src/patch.rs`); a patch file's `rig` names Signal's patches after the sampler, switched by program changes on the timeline (`src/rig.rs`).
- Articulations: keyswitch notes and `timeline-notes.draft/2`'s typed articulations become the CC58 the patch selects by (`src/articulation.rs`).
- It decodes what's played: the timeline's notes when read, the keyboard when live input first comes.
- Its editor (`src/editor.rs`) is Signal on the family's frame, opened from Session. On Linux it renders with wgpu offscreen and a softbuffer copy (`softbuffer-blit`), and its root fills the window itself (a plug-in window's document gives the frame no height).
- Build: `cargo build -p signal-clap --lib` makes `libsignal_clap.so` (`.dylib`, `.dll`); rename it `Signal.clap` (a bundle on macOS) in a CLAP folder. `test_plugins::signal()` does this for the tests.
- Tests: its own (`cargo test -p signal-clap`), and Session's engine playing it sandboxed (`cargo test -p studio-engine --lib signal_clap`).
