# chart-bench

**Dev tool.** Current.

The chart view alone, fast to build: the engraved page and its input modes on a made-up chart (or any `.kf` file), in memory, with no engine. Every edit uses the chart's own rules, undo included.

- Run: `just bench chart` (`--fixture <name>` from `keyflow-lang/fixtures/charts`, `--file <song.kf>`, or `--check` for a windowless pass).
- Used by: whoever works on the chart view (`notation-view`); no crate depends on it.
