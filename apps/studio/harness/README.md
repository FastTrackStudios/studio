# Harness scripts

Scripts for `studio-harness` (`studio::harness`): a real session, headless.
The golden session is copied fresh from its fixture for every run, opened by
an offline engine, and shared on a relay on 127.0.0.1. Everyone a script
names joins over that relay, each with their own copy of the project and their
own window (the whole app, every panel).

```sh
just harness apps/studio/harness/together.harness                  # exact: the same state and pictures every run
just harness apps/studio/harness/together.harness --live --gpu     # as the desktop window runs, each frame on the GPU
just harness apps/studio/harness/together.harness --trace target/harness/trace.json --frames target/harness/frames.tsv
just harness-profile apps/studio/harness/together.harness --live   # under samply: target/profiles/harness.svg
```

The steps are listed in `studio::harness::script`'s documentation. In short:

- **People and frames:** `join`, `as`, `Name:` before a single line, `frames`.
- **Through the window:** `point`, `press`, `release`, `click`, `drag`,
  `wheel`, `key`.
- **As actions:** `do <json>`, `select-time`, `razor`, `select-items`,
  `marquee`, `select-tracks`, `fold`, `play`, `stop`.
- **Checks and output:** `sync`, `expect`, `shot`, `state`, `tracks`, `items`.

Tracks are named as they're called. When names repeat, put the names of
folders above the track before it, such as `Snare/Top` or `Clean/L/Main`.
Quote a name with spaces: `"Violin 1"`.

What a run writes goes in `target/harness`:

- the pictures `shot` takes;
- what each copy holds (`state`);
- with `--frames`, every window's frame times;
- with `--trace`, every span, for Perfetto.

The run itself prints a table of each person's frame times.
