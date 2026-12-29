# Telemetry: where it goes, the key, and how to turn it off

Every app calls `telemetry::setup::init(name)` first in `main`. It prints to
stderr (events at info and above; with `RUST_LOG` set, what that asks for and
each span as it closes) and exports OTLP (spans at info and above, and every
metric) over HTTPS to **`https://otel.fasttrackstudio.app`**, the public OTLP
endpoint in front of OpenObserve (`observe.fasttrackstudio.app`; infra#61). A
shipped build does this out of the box, so debugging data from every install
reaches us.

What is built, and what is only designed, is marked on each line.

## Where it goes

`telemetry::setup` decides in this order (`destination`, with tests):

1. **Off** if `OTEL_SDK_DISABLED=true`, `DO_NOT_TRACK=1` or `FTS_TELEMETRY=off`.
2. **A collector the environment names**: `OTEL_EXPORTER_OTLP_ENDPOINT` (or
   `…_TRACES_ENDPOINT`), credentials from `OTEL_EXPORTER_OTLP_HEADERS`. A
   developer's own collector. It's probed at start and skipped if nothing
   answers. Use this to send to `http://localhost:4318`.
3. **The default**: `https://otel.fasttrackstudio.app/v1/{traces,metrics}` with
   the ingest key in the `X-Ingest-Key` header. The key is `FTS_OTLP_INGEST_KEY`
   at run time, else the one baked into the build.
4. **A build with no key and no named collector exports nothing**, and says so
   once on stderr. The build does not fail.

Offline never stalls the app: spans queue in a bounded batch (a full one
drops), exports run on their own threads, and one gives up after 3 seconds,
so quitting offline waits that long at most.

## The ingest key

A write-only key: it can post OTLP to the telemetry streams and nothing else
(no read, no admin). It is in every shipped build, so treat it as public: what
protects the VPS is that it can only write, plus the limits in front of it
(2 MB per request, 300 requests a minute per address: infra `otel.nix`).

- **Source of truth**: `observe/otlp-ingest-key` in infra's
  `secrets/architect-vps.yaml` (sops). Keeper owns it.
- **Baked in at build time, never committed**: the build reads
  `FTS_OTLP_INGEST_KEY`; the `telemetry` crate embeds it with `option_env!`
  (`setup::BAKED_INGEST_KEY`). Changing the key changes the crate's cache key
  (checked under kache: a build with another key, or none, never restores
  another's).
- **Where each build path gets it** (`scripts/bundle/lib.sh`, `load_ingest_key`):
  `FTS_OTLP_INGEST_KEY` if set; else the file `~/.config/fts/otlp-ingest-key`
  (or `$FTS_OTLP_INGEST_KEY_FILE`), which must be mode 0600 or 0400; else the
  macOS keychain item `fts-otlp-ingest-key`. Used by `macos.sh`, `ios.sh` and
  `linux.sh`. On airlock: the file or the keychain. On battleship, for a dev
  build: `export FTS_OTLP_INGEST_KEY=…` from the same file. Never `echo` it.
- **CI**: `.github/workflows/ci.yml` builds nothing that ships and doesn't get
  the key. A release workflow, when there is one, takes it from a GitHub
  Actions secret on FastTrackStudios/studio.
- **Web**: the page can't run `setup::init` today (the wasm build has no
  exporter), so a web build sends nothing yet, and so has no notice and no
  switch. They come with the exporter. *Designed*: a browser exporter
  with the key in the JS (accepted: it is write-only, CORS-limited and
  rate-limited).

### Rotating it

1. Mint a new key: change `observe/otlp-ingest-key` in infra (Keeper), deploy
   (`nix develop -c just deploy`; note the generation for rollback).
2. Rebuild and ship every app with the new `FTS_OTLP_INGEST_KEY`.
3. Installs still on the old build go quiet (a 401, which the exporter
   swallows), nothing else breaks.

Today the key receiver reads **one** key file (`bearertokenauth` with
`filename`), so step 1 is a cut-over: old builds stop at the deploy. To retire
a key gradually, infra needs the receiver to accept a list of tokens first
(*not built*; check the collector version supports it).

**Open**: today this one key is also what CI and Drive use to send
(`otelcol`'s key receiver, 127.0.0.1:4320), and rotating it cuts them too. A
key of the apps' own, with its own limits and its own `fts.ingest` tag, needs
an infra change (a second key receiver). The 300 requests a minute are per
address, not per install.

## Privacy: what a stranger's install sends

*Built* (`telemetry::privacy`, tests in the crate):

- **Resource** on every span and metric: `service.name`, `service.version`,
  `fts.commit` (release bundles; a dev build says `dev`), `os.type`,
  `host.arch`, and `fts.install_id`: a random 128-bit id made once per install
  and kept in the install's config folder (`install-id`). It is not derived
  from the machine or the account. **No hostname, no username, no paths.**
  `FTS_MACHINE_LABEL=voyager` adds `fts.machine`; only our own machines set it
  (so "Signal on Voyager" can be asked); an install never does.
- **The choice**: the file `telemetry` in the config folder holds `off` or `on`
  (`privacy::Consent`). `off`: nothing leaves the machine (no spans, metrics or
  crash events), and no install id is made. No file: *unasked*, which runs, and
  `Consent::needs_notice()` is true so the app shows the first-run notice;
  answering it writes `on` or `off`. The folder is `FTS_CONFIG_DIR`, else
  `~/Library/Application Support/FastTrackStudio` (macOS, iOS),
  `%APPDATA%\FastTrackStudio`, or `$XDG_CONFIG_HOME/fasttrackstudio`.
- **Scrubbing**: `privacy::scrub` takes the home folder, any user's folder
  (`/Users/x`, `/home/x`, `C:\Users\x`), e-mail addresses and the value after
  `token=`, `key=`, `password=`, `secret=`, `Bearer ` or `X-Ingest-Key:` out of
  free text. A crash's message goes through `privacy::scrub_message`, which
  also takes out quoted text and paths (a path to the code stays).
- **What a person made or is called** (`telemetry::withheld`, before the span
  exporter): text leaves in a span only under a field's name listed there, and
  only as one of the code's own words (`source = "mouse"`). Of an action goes
  its name (`Song.SetChart`), never what it was asked with; of a log line goes
  where it is in the code (`file:line`), never its words; an error's text and
  every other string is exported as `<withheld>`. Numbers go as they are. A new
  field whose text agents need is added to the list there. The whole text is
  printed on the machine (stderr). A metric's fields are its labels, and are
  not looked at: only the code's own words go there.

- **The first-run notice** (`telemetry-view`'s `TelemetryNotice`): a card at the
  foot of the main window while the choice is *unasked*. It says what is sent,
  where to, and that Settings turns it off. *OK* writes `on`, *Turn it off*
  writes `off`; it never comes back after either. It covers nothing the app
  needs: the app works under it. The apps of one computer share the file, so
  one answer is for all of them; on iOS each app has its own folder and asks
  once. It isn't shown when the environment has turned telemetry off, nor in a
  window drawn headless (a test, a picture). A window opened for a recording
  on an install that hasn't answered shows it: set `FTS_TELEMETRY=off` for it.
- **The switch in Settings** (`TelemetrySettings`): Session, Ignition and Studio
  have it in Settings, Privacy; Signal and Keyflow have a gear at the right of
  the title strip (on a phone's width, of the top bar). It shows the choice in
  force. **A change takes effect the next time the app opens** (`setup::init`
  reads the choice once; a crash report alone reads it as it is sent), and the
  switch says so. When `FTS_TELEMETRY`, `DO_NOT_TRACK` or `OTEL_SDK_DISABLED`
  has turned telemetry off, the switch is off, names the variable and can't be
  pressed. A choice that couldn't be written is said beside it, and the switch
  goes on showing what is in force. It is the choice, not the export: a build
  with no key shows it on and sends nothing.
- **iOS** draws the same notice and switch (Session, Ignition and Signal run the
  same windows there).

*Not built*:

- **At the VPS**: a scrub of paths and e-mails in the collector as a second
  wall; sampling that always keeps errors, slow spans and crashes; per-install
  limits. Infra changes, not made.

## Crash reports

*Built* (`telemetry::crash`; `setup::init` installs it): a panic

1. writes a report to `<config folder>/crashes/` (always, even when telemetry
   is off: it never leaves the machine; the newest 20 are kept);
2. when exporting, and the person hasn't said `off`, sends one span named
   `crash`, status ERROR (so sampling keeps it), with `crash.app`,
   `crash.version`, `crash.commit`, `crash.os`, `crash.arch`, `fts.install_id`
   and `crash.report` (message, location and backtrace, scrubbed, at most
   16 KB), and flushes it before the process goes on dying;
3. runs the hook that was there (the message on stderr).

*Not built*: iOS crash logs through the App Store Connect crash script into
the same stream; a native crash (a signal, not a panic) is not caught.

## Querying it

`scripts/observe` (docs/agents/observability.md): `crashes`, `errors` and `sql`
over OpenObserve's search API as the read-only service account, whose password
is a 0600 file (`~/.config/fts/observe-agent-password`) that the owner or
Keeper places. Its field names for crashes and errors are *provisional* until
the first real crash has been seen. Infra's `just observe-query` does the same
with the admin's age key, which agents don't use.
