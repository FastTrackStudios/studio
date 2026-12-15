# Issues: the label scheme

Every open issue carries at least one `app:` label. Triaged 2026-12-15, after the
rewrite became `main` (#1161) and the apps split (`docs/apps.md`).

## `app:` — which product it is about

| label | what it covers |
|---|---|
| `app:session` | the main DAW: arrangement, tracks, mixer, recording, automation, editing, sync of a session |
| `app:signal` | the rig and all DSP: plug-ins, effects, instruments, sampler, profiles, patches, faces, libraries |
| `app:ignition` | lights: busking, DMX, the stage visualizer, projection |
| `app:keyflow` | Keyflow, its own app and built into Session: charts, chart setlists, parts, following playback, engraving, lyrics |
| `app:fasttrackstudio` | the org app and web (fasttrackstudio.app, `web/site`): teams, setlists, shares, client reviews, the community library, accounts, onboarding |
| `app:engine` | shared engine and platform: audio engine, devices, plugin hosting, sync protocol, build, CI, distribution, agents and MCP |

An issue can have several. Pick by what the issue is about, not by the crate it
touches. A chart issue about Session's chart lane gets `app:keyflow` and
`app:session`. Use `app:engine` alongside a product label only when the work is
really shared.

## Other labels

- **`area:*`** is the feature area (mixer, automation, plugins, …), kept beside `app:`. There is no `area:signal`, `area:ignition` or `area:keyflow`: those are `app:` labels.
- **`priority:now`**, **`priority:next`**, **`priority:later`**: now is the current direction (onboarding journeys, the community library, Signal faces and UI, Session mixing, Ignition polish, plugin hosting, every DSP on iOS); next follows it; later is valid but not scheduled. No priority label means not yet judged.
- **`needs-decision`**: waits on the owner. Never closed by triage.
- **`superseded`**: closed as not planned because the rewrite or the app split replaced it; the closing comment says by what.
- **`tracking`**: an umbrella issue. Triage adds labels to it and nothing else.
- **`needs-triage`**: not yet looked at. Remove it when you label and prioritise.
- `ready-for-agent`, `ready-for-human`, `needs-info`, `blocked`, `in-progress`, `parked`: state, as their descriptions say.

## Triage rules

- Close as completed only with a PR or commit named in the comment.
- Close as not planned with `superseded` and say what replaced it.
- Close a duplicate as duplicate, linking the issue kept.
- An issue that is still right but names old paths or the single-app model keeps its text; add a short `Update (date)` note with the current path.
- Never write a bare `@name` in a comment: GitHub notifies that person.
