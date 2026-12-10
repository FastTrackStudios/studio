# printpdf 0.8.2, patched

crates.io's printpdf 0.8.2, unchanged except one thing: its JavaScript API
(`src/wasm`, the `Pdf_HtmlToDocumentSync`-style `#[wasm_bindgen]` exports)
is compiled only with the new `wasm-api` feature.

Why: on wasm32 those exports are always in the module, and every export
is a root for `dx bundle --wasm-split`. Through them the page's first
download kept everything they reach (HTML layout, usvg, image decoders),
and with it about 3 MB of the Session chunk's code, which shares those
crates. Studio never calls the JS API; the engraver calls printpdf from
Rust.

Only `Cargo.toml` (examples/tests dropped, `wasm-api` added) and
`src/lib.rs` (two `#[cfg(feature = "wasm-api")]`) differ from the release.
Drop this copy once upstream gates the module.
