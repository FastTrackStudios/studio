# view-bench

**Dev tool.** Current.

One view in a window, fast to build and with no engine: the arrangement, the mixer, the progress bar, the transport, video or signal, showing a fixture or a session's file.

- Run: `just bench <arrangement|mixer|progress|transport|video|signal>` with `--fixture <name>` (`song` unless given) or `--session <folder | file.session | file.rpp>`; `--headless` for no window.
- Used by: whoever works on a view; no crate depends on it. To drive a view from a running Studio's real session, use `apps/studio/view-bench-join`.
