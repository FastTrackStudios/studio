# kf

**Command-line tool.** Current.

The `kf` CLI: parse, render, convert and align Keyflow (`.kf`) charts. A library holds the command tree; `src/main.rs` is a thin binary over it.

- Run: `cargo run -p kf -- --help`.
- Features: `onnx`, `whisper` and `download` add lyric alignment and model downloads. `reaper` and `orchestra` don't build yet (`Cargo.toml` says what each waits for).
- Used by: run by hand; no workspace crate depends on it. The language server for editors is `apps/keyflow-lsp`.
