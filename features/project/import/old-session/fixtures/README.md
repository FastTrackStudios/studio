# old-session fixtures

One small song folder per layout old Studio (6985ad98f) saved a song in,
each written by old Studio's own writers, called as a library. None is
anyone's real session: all are made from one small song,
[`song.rs`](song.rs). The tests (`../tests/fixtures.rs`) include the same
file, so what each folder opens to is compared with exactly what was
written into it.

| Folder | Layout | Written by (old Studio) |
|---|---|---|
| `one-file/Small Song/` | `Small Song.session`, the song store (SQLite): the project on its `main` branch, the session document in its `session` part | `session_format::store::Store`, `session_sync::SessionDoc::write`, `Store::compact_part` with the session `song_file::convert::session_from_project` seeds |
| `pair/Small Song/` | the store without the part, beside `Small Song.fts-session`, the session document in a document file (`ARCHDOC`) | the same store; `session::file::SessionFile::import` and `save` |
| `pair-snapshot/Small Song/` | the store beside a `.fts-session` that is a bare Loro snapshot, from before the document file | the same store; the snapshot, as `SessionFile::open_or_import` read one |
| `schema-1`, `schema-2`, `schema-3` | the `one-file` store holding the document as those schemas wrote it, for old songs never opened since | each schema's own `doc.rs` and `model.rs`, from the last commit that wrote it: [`older-writer/write.sh`](older-writer/write.sh). Schema 1 was only ever shared between open sessions, never kept in a store: its folder is made to read it through the same door |
| `styx/Small Song/` | `Small Song.session/`, a Styx manifest and `objects/`, one of them the REAPER project it was made from ([`styx-source.RPP`](styx-source.RPP)) | `session_format::DawProject::import_rpp_file` and `save` |

[OLD-TESTS.md](OLD-TESTS.md): the old format's own tests, and what stands for
each now.

The song: a Drums folder holding Kick and Snare, with Bass and Vocal
beside it. It has:

- strips: volume, pan, mute, solo and polarity;
- a send from Snare to Bass;
- Kick's EQ, with parameter values, and its Comp, switched off, with a
  saved state kept in the store as a blob;
- the master's volume and its limiter;
- automation on a track's volume, an effect parameter and a pan;
- items with fades and an offset, a second take, stretch markers, a
  muted item and a MIDI clip;
- two fixed lanes on Vocal with a comp across them;
- a tempo and meter change, a marker, two regions and a chart.

Old Studio's project document is at schema 4 in every fixture, because
6985ad98f writes nothing older. Schemas 1 to 3 read through the same
reader (`../src/doc.rs`), and anything such a document lacks opens at the
engine's defaults. The import says so when it opens one
(`What::OldSchema`).

The engine's test of the import (`apps/studio-engine/tests/old_sessions.rs`)
keeps its own copy of `one-file/Small Song/Small Song.session`, in
`apps/studio-engine/tests/fixtures/old-session/`. Copy it again when the
fixtures are written again.

## Writing them again

```sh
rm -r one-file pair pair-snapshot styx    # the writer won't overwrite
just old-session-fixtures /path/to/old-studio-at-6985ad98f
```

`writer/` is a cargo project of its own, not a member of the workspace.
The recipe writes `writer/Cargo.toml` from `writer/Cargo.toml.in` with the
checkout's path, copies the checkout's `Cargo.lock` beside it, and runs
the writer. The writer builds in `writer/target`, so the old checkout is
only read. The tests compare what the files hold, never their bytes, so a
fixture written again passes as the one before it did.
