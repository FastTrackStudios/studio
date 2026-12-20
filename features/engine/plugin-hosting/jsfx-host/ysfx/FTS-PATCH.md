# ysfx, trimmed, unpatched

JoepVanlier's ysfx (the maintained fork of jpcima's), at
`5c3452fee62583aa3d1b7e877d0c758c4024af89` (2026-08-19), with its
`thirdparty/dr_libs` submodule at `f13cbcfd06afe7287f99b1bb5982cefdf3d6a974`.
<https://github.com/JoepVanlier/ysfx>.

Only what the library needs to run a JSFX without graphics is kept, each file
as it is upstream: `include/ysfx.h`, the core `sources/` (no `lice_stb`, no
plug-in), WDL's EEL2 and the WDL headers it includes, `fft.c`, ysfx's GAS port
of EEL2's x86-64 code generator (`sources/eel2-gas`), and `dr_flac.h` /
`dr_wav.h` (a JSFX's audio files). The list is the compiler's own
(`clang -MM` over every source `build.rs` builds, with its definitions), plus
the other architecture's code generator. Nothing is changed.

Licences, each kept beside its code:

- ysfx: Apache License 2.0 (`LICENSE`), Copyright 2021 Jean Pierre Cimalando
  and contributors.
- WDL / EEL2: Cockos' zlib-style licence (`thirdparty/WDL/LICENSE.txt`),
  Copyright 2005 and later Cockos Incorporated.
- The EEL2 GAS port: `sources/eel2-gas/LICENSE.txt`.
- dr_libs: public domain or MIT No Attribution (`thirdparty/dr_libs/LICENSE`).

All are GPL-3.0-compatible. The JSFX themselves aren't here: Session loads
them from REAPER's Effects folder where REAPER is installed.
