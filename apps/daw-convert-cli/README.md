# daw-convert

Another DAW's project to a REAPER project, from the command line.

```sh
daw-convert convert Song.logicx Song.rpp
daw-convert convert Song.logicx Song.rpp --audio-base /Volumes/Studio/Song/Audio
```

The input's extension picks the converter: `.logicx` (Logic Pro), `.ptx` `.ptf`
`.pts` (Pro Tools), `.als` (Ableton Live), `.aaf`, `.dawproject`. What each one
converts, and what it leaves out, is in the docs of its crate
(`features/project/convert`).

`--audio-base <folder>` names every audio file under that folder instead of where
the project keeps it. Use it when the `.rpp` will be opened on another machine
than the one that has the project (Logic Pro and Pro Tools).

Two more, on REAPER's own files:

```sh
daw-convert summary Song.rpp                              # its tempo, tracks, items, markers and regions
daw-convert combine Set.rpl Set.rpp [--gap 2] [--trim]    # the projects a list names, one after another, as one
```

Exit status: 0 converted, 1 the conversion failed, 2 the command line was wrong.

A build without an ingest key prints a one-line telemetry warning on every run;
`RUST_LOG=error` silences it.

```sh
cargo run -p daw-convert-cli -- convert Song.logicx Song.rpp
```
