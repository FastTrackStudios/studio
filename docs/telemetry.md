# Telemetry: where it goes, the key, and how to turn it off

Every app calls `telemetry::setup::init(name)` first in `main`. It prints to
stderr and exports OTLP (spans at info and above, and every metric) over HTTPS
to **`https://otel.fasttrackstudio.app`**, the public OTLP endpoint in front of
OpenObserve (`observe.fasttrackstudio.app`; infra#61). A shipped build does
this out of the box, so debugging data from every install reaches us.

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
  exporter), so a web build sends nothing yet. *Designed*: a browser exporter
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

- **Resource**: `service.name` and the SDK's own `telemetry.sdk.*`. No hostname,
  no username, no paths: `Resource::builder()` has no host or process detector.
- **Spans and metrics**: whatever the code puts in them. *Not yet audited* for
  paths with usernames, emails or tokens; the rule is that none go in a span
  field (`logging-best-practices`, `rules/fts-rust.md`).
- *Designed, not built*:
  - a random per-install id (never derived from the machine or the account);
  - a first-run notice and a setting to turn telemetry off (an install that
    says no never exports: App Store compliance);
  - a scrub in the collector for paths and emails, as a second wall;
  - sampling at the VPS that always keeps errors, slow spans and crashes.

Until the setting exists, the switches are the environment ones above
(`FTS_TELEMETRY=off`, `DO_NOT_TRACK=1`).

## Crash reports (*designed, not built*)

A panic hook that sends one crash event (backtrace, app, version, commit,
machine class, the install id) and writes a crash file locally; iOS crash logs
come through the App Store Connect crash script into the same place.

## Querying it

`scripts/observe-query` in infra (`just observe-query "<sql>"`) with the
read-only `agent` account; see infra's README, "Observability". Streams:
`container_logs`, `host_journal`, `caddy_access`, `app_logs`; traces in
`default`. An agent-facing skill for "the last crash of Signal on Voyager" is
*designed, not built*.
