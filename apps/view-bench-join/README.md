# view-bench-join

**Dev tool.** Current.

One view in a window, joined to a running Studio's session as one more person: the real project, everyone's edits and selections, its own edits sent to all, without linking the engine.

- Run: start `studio` (it prints `the session is at 127.0.0.1:<port>`), then `just bench-join <arrangement|mixer|progress|transport> 127.0.0.1:<port>`.
- Used by: whoever works on a view against real session data; no crate depends on it. Without a running Studio, use `apps/view-bench`.
