# studio-assembly

**Platform assembly (desktop).** Current. No logic: it names and wires.

What the desktop app is made of: each person's copy of the project (the Loro document), the carriers the copies talk over (a Unix socket behind a per-session pass, a loopback relay for tests and the showcase, the lights' link on the local network), each wrapped in `Traced` once.

- Used by: `apps/studio`, `apps/ignition`, `apps/studio/engine` and `apps/studio/view-bench-join`.
- The engine's own assembly is `apps/studio/engine-assembly`; the phone's is `apps/studio/ios-assembly`; the web's is `apps/studio-web/web-assembly`.
