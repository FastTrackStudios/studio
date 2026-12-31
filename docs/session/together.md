# Working together: limits, counters, proofs

What an open song shared by several people or devices is held to, what's
counted while it is, and how each promise is checked. How it works:
[`PROTOCOL.md`](../../features/session/sync/PROTOCOL.md) (the messages) and
[`devices-and-modes.md`](../devices-and-modes.md), section 11 (another computer).

## Limits

| What | Limit | Where |
|---|---|---|
| One message | 8 MiB; a longer change goes in up to 1024 parts, so 8 GiB | `carrier::SMALLEST_MAX_MESSAGE`, `session_link::frame` |
| Unfinished changes in parts, of one sender | 4; the oldest is dropped and asked for again | `MOST_UNFINISHED` |
| Waiting for one device over iroh | 32 MiB while it takes nothing for 10 s; 512 MiB while it does | `iroh_carrier::{MOST_WAITING, TAKES_NOTHING, MOST_HELD}` |
| A repair | at the next heartbeat: 2 s | `session-host` |
| Gone from the others | after 6 s of silence | `session::PRESENCE_TIMEOUT_MS` |
| A dead line noticed | 5 s (iroh), 3 s (LAN) | `home_link::desk`, `lan_carrier::SILENCE` |
| Joining again | after 0.25 to 1 s (iroh), 0.5 to 5 s (LAN), for as long as it takes | the same |
| Kept by a browser for the line | 1.5 MB of changes a song | `elsewhere_view::Unsent` |
| Wrong pairing codes | 5, then the code is dead | `home_machine::code::MOST_TRIES` |
| People at once | no number is set; sixteen copies are run for an hour (below) | |

A guest changes nothing: the fader, the transport and who may do what are
refused in their own window (`session::Role`). One person leads at a time.

## Counters

They go to telemetry with "direct" or "relay" and never a name, a key or an
address (`telemetry::metric`):

| Counter | What it says |
|---|---|
| `remote_delay_ms`, `remote_round_trip_ms` | how far behind home a listener hears it, and the line there and back |
| `remote_breaks`, `remote_late_frames` | how often the sound broke off, and for how long |
| `remote_repeated_frames` | frames played twice rather than run dry |
| `remote_missed_frames` | frames home couldn't send in time |

In the program, for a test or a look: `session_link::Link` counts what it `sent`
and what it dropped as another song's (`foreign`), `carrier::Traffic` what's in
flight, `Hub::waiting` and `Song::waiting` the changes that wait for the line.

## Proofs

| Promise | How |
|---|---|
| Copies agree after loss, repeats, delays, splits, leaving and coming late | `cargo test -p project-document faults`; `SEED=<n>` repeats one, `ITERATIONS=<n>` tries more |
| So do sixteen, for an hour of their time | `just soak-sync` (its numbers are in [`PERF.md`](../../PERF.md)) |
| Four real processes: a late one, one that hangs, one that dies, then the host | `cargo test -p studio --test integration -- --ignored four_studios` |
| Two and four of them over and over | `just soak-two-processes` |
| Two engines apart start and stay together | `cargo test -p studio-web-engine follow::` |
| Seen in the windows | `just showcase line-lost` (late, loss, recovery), `just showcase who-leads` (roles, the lead handed on) |
