# signal-web

**Web module of Signal's rig** (an assembly, not an app). Current.

A live rig's patches run in an AudioWorklet: a wasm module with a plain C ABI and no bindgen, plus the page-side scripts in `js/`. It is the same DSP the desktop engine runs. The page of Signal on the web is `apps/signal` itself, built for the web; this is the module that page loads.

- Build: `just signal-into <out>` (`just web-signal` for Studio's page); it copies `signal_web.wasm` and `js/*` to `signal/` beside the page.
- Used by: `apps/signal/desktop-assembly` (it compiles `effects.rs` and `rig.rs` from here), and the web builds of Studio and Signal.
