# Effects: one folder each, four crates

Every effect is `features/dsp/<family>/` with the reverb's four crates:

| Crate | Kind | Depends on | Tests it owes |
|---|---|---|---|
| `<family>` | contract | `parameters` | every parameter checks, ids unique, `PARAMETER_COUNT`/`position`, the profile table's own |
| `<family>-dsp` | library | `<family>`, `dsp-core` | its algorithms and golden renders (moved); the contract's numbers equal its own where it holds a table |
| `<family>-engine` | impl | `<family>`, `<family>-dsp`, `processor`, `audio`, `time`, `architect` | `process` by hand equals the `-dsp` called directly through parameter changes; no allocation on the audio thread while another thread sets parameters; latency measured with an impulse; the goldens through `process`; `processor-conformance` |
| `<family>-view` | ui | `<family>` (a `-dsp` only to draw with its maths, said in the manifest) | its faces render |

- The contract's `parameters()` order is a slot's numbering; ids, ranges and defaults are the plug-in's (pinned by the `-view`'s `tests/parameters.rs`).
- The engine is a controller/processor pair: the controller turns `(number, normalized)` into plain values and publishes them; `set_all` takes a slot's whole list, so a value taken off goes back to its default. Anything that allocates in the `-dsp` (a new algorithm, a rebuilt network) is built on the controller's side and handed over by command.
- One line in `apps/studio/engine-assembly/src/effects.rs` makes `fts:<family>`; only the assembly uses an engine (`cargo xtask layout`: editing it recompiles the assembly and the app).
