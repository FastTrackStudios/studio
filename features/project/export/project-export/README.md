# project-export

Exporting the song as another program's project (old `MIX_EXPORT`, a
REAPER `.RPP` beside the song's file): the request, the file-name rule
(never over the song's own file, never out of its folder), the answer and
the refusals. Writing the file is an implementation's: an `.RPP` writer
beside the reader in `features/project/import/rpp`.

## Wiring

- **State**: none: exporting reads the project and writes a file.
- **Action** (proposed): a request `export_project` (`ExportRequest`,
  answering `Exported`, effect `Reads`: it changes neither the song nor
  playback), dispatched by the engine to the writer after `file_name`.
