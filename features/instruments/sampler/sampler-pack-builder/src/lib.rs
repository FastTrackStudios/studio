//! The sampler's pack builder: the generators that decode a Kontakt
//! library's shipped values and script into the engine spec
//! (`sampler_dsp::spec`), and the specs they and people write.
//!
//! The work is data and scripts, not Rust: `orchestra/generators` (Cinematic
//! Studio strings, woodwinds, brass, solo strings, MOJO 2, Damage) and
//! `fretted/generators` (Shreddage) read a decoded instrument (`_ksp/<NKI>/`:
//! `groups.json`, `zones.tsv`, `persistent_*.tsv`, the KSP) and write its
//! `_patches/<instrument>/section.styx`; `*/specs` hold the library specs
//! (the authored interpretation) and the pack groupings (`*-packs.styx`).
//! README.md says how to run them. `sampler-dsp`'s `pack_builder_specs`
//! test loads every spec through the engine, so a field the engine drops or
//! renames fails there.
