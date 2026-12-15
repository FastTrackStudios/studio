# sampler-pack-builder

The tools that turn a Kontakt library we own into what the sampler plays: a
decoded instrument and its script become engine-spec overlays
(`section.styx`), next to the library specs people write. Ported as they were
from the archived `FastTrackStudios/signal` repository
(`features/rigs/orchestra/{tests,specs}`, `features/rigs/fretted/{tests,specs}`
at `eca659b2`), which had them from Studio before Signal moved out (#512,
#520). Only paths changed.

| Folder | What |
|---|---|
| `orchestra/generators/` | Cinematic Studio (strings, solo strings, woodwinds, brass), MOJO 2, Damage: decode wrappers, the spec generators, fits and null-test tooling |
| `orchestra/specs/` | the library specs (`cinematic-*.styx`, `mojo2-horns.styx`, `pacific-*.styx`) and the pack groupings (`*-packs.styx`) |
| `orchestra/strings-behaviour.md` | the strings' behaviour spec |
| `fretted/generators/`, `fretted/specs/` | Shreddage |

`sampler-dsp`'s test `pack_builder_specs` loads every library spec here
through the engine's `LibrarySpec` (it reads them by path, so this crate
depends on nothing).

## The pipeline

1. **Decode** the instrument (zones, groups and their modulators, insert
   effects, the KSP, its persistent values) into `<library>/_ksp/<NKI>/`.
   This needs the `nki` decoder (`NKI_BIN`; not in this repository, see
   below) and the library's Native Access key, which the scripts read from
   `NativeAccess.xml` and never print. `orchestra/generators/kontakt_decode.py`
   decodes many at once.
2. **Sync the zones** into `<library>/_patches/<Section>/library.styx` and
   inject the loop points: the pack CLI's `zones sync-tsv` and `loops inject`
   (`SIGNALPACK_BIN`).
3. **Write the instrument's numbers** as `section.styx`: one generator per
   library family.

`orchestra/generators/css_section.sh "<instrument>"` runs all three for one
Cinematic Studio instrument (`"2nd Violins"`, `"CSW Solo Flute"`,
`"CSB Solo Trumpet"`, `"CSSS Violin I"`); `DECODE_ONLY=1` stops after the
decode. For the others:

```sh
python3 -I orchestra/generators/mojo_instrument_spec.py "<MOJO 2 root>" [<NKI name> …]
python3 -I orchestra/generators/csss_instrument_spec.py "<_ksp/CSSS Violin I>" > "<_patches/Solo Violin>/section.styx"
python3 -I fretted/generators/shreddage_section.py …     # see its docstring
```

The engine reads `library.styx` with its `section.styx` overlay and the
library spec (`PlayerPatch::load_merged`).

## Not here yet

- **The decoder** (`nki`, `nki-styx`, `ncw`, `nkx`; repository
  `FastTrackStudios/nkx-extract`). It is held back: its NCW codec carries no
  licence (it comes from the same effort as `ni-file`), and parts of its
  preset parser follow `ni-file`'s layout, which has no licence either.
- **The pack CLI and assembler** (`signalpack`: `build`, `spec get/set`,
  `zones sync-tsv`, `loops inject`, `check`, `transcode`; `build_cs_packs`,
  `build_ni_packs`). They were the archived Signal sampler's `pack_cli.rs`
  and examples, written against its pack writer, which Studio's sampler
  doesn't have yet. Until they come, the archived repository's build of
  `signalpack` runs steps 2 and the pack builds.
