# Asking what the apps sent: crashes, errors, spans

Every app exports to `observe.fasttrackstudio.app` (OpenObserve) by default
(`docs/telemetry.md`). `scripts/observe` asks it, read-only.

```sh
scripts/observe crashes --app signal --machine voyager   # the last crash of Signal on Voyager
scripts/observe crashes                                   # the last 5 crashes, any app, a month back
scripts/observe errors --app ignition --since 1h          # Ignition's error spans in the last hour
scripts/observe sql -t traces 'select * from "default" limit 1'   # look at a row: what fields exist
scripts/observe sql -t logs --since 1d 'select * from app_logs limit 20'
```

It prints one JSON object per line (`jq` them). `--since` is `90m`, `1h`, `7d`;
`-n` is how many rows.

## The password

The read-only service account's password is a file, **mode 0600**, read by the
script and given to curl on its stdin: never an argument, never printed.

- Default path `~/.config/fts/observe-agent-password` (`FTS_OBSERVE_PASSWORD_FILE`
  to move it); account `agent@fasttrackstudio.app` (`FTS_OBSERVE_USER`).
- **Who places it**: the owner, or Keeper (`secrets-handling`): the password is
  `observe/agent-password` in infra's `secrets/architect-vps.yaml`, decrypted with
  the key only they hold. An agent that finds no file stops and says so; it does
  not use another key to get one. The account is read-only because OpenObserve
  OSS has no roles: Caddy's path allowlist (search, streams, values) is what
  makes it so (infra#61).
- Without the file: `no password file at …`. With a file others can read:
  `not 0600: not read`.

## What is where

- Spans (and a crash is a span) are in the traces stream `default`: `-t traces`.
  A crash is the span `crash`; an error is a span whose status is ERROR.
- Text in spans is `<withheld>` unless it is the code's own (`telemetry::withheld`): a log line is
  its `file:line`, an action its name; read the words in the code at the span's commit.
- Resource fields on every span: `service_name` (the app), `service_version`,
  `fts_commit`, `os_type`, `host_arch`, `fts_install_id` (random, per install),
  and `fts_machine` on our own machines only (`FTS_MACHINE_LABEL`, e.g. voyager).
  There is no hostname and no username, by design.
- The infra side's own logs (`container_logs`, `host_journal`, `caddy_access`,
  `app_logs`) are in the logs streams: `-t logs`.

**Provisional**: the field names `crashes` and `errors` filter on (`crash_app`,
`fts_machine`, `span_status`, `operation_name`) are OpenObserve's flattening of
the attributes the code sets; they have not yet been checked against a real
crash. If `crashes` says nothing, run the `select * … limit 1` above and fix the
names in `scripts/observe`.

## Not here yet

Crashes in iOS apps via the App Store Connect crash logs; a native crash that
is not a panic; the web apps (no exporter in the browser build yet).
