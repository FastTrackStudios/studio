# project-export

Exporting the song as another program's project, beside the song's file: a
REAPER `.RPP`, or a `.dawproject`, which other DAWs open. This is the
request, the file-name rule (never over the song's own file, never out of
its folder), the answer and the refusals. Each format's writer is a library
beside it: [`project-to-rpp`](../project-to-rpp) and
[`project-to-dawproject`](../project-to-dawproject). Both say in the answer
what the song holds that the file doesn't.

The other formats Studio reads (`../../import`) are read only.

- **State**: none: exporting reads the project and writes a file.
- **Action**: `project_export.export_project` (`ExportRequest`, answering
  `Exported`; it changes neither the song nor playback).
