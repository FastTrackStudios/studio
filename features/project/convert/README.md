# Converting other DAWs' sessions to REAPER

One folder, one crate per source DAW, and the pieces they share.

| Crate | Kind | What it does |
|---|---|---|
| `daw-convert` | library | `convert(input, output)` and `convert_to_rpp(path)`: picks the source crate by the input's extension |
| `daw-convert-rpp` | library | what every conversion shares: REAPER colours, deterministic GUIDs, takes on fixed lanes, plug-in blocks |
| `daw-convert-ableton` | library | an Ableton Live set (`.als`) |
| `daw-convert-protools` | library | a Pro Tools session (`.ptx`, `.ptf`, `.pts`): playlists become fixed lanes, and the plug-ins that write one patch in every format keep it (`plugin_state`) |
| `daw-convert-logic` | library | a Logic Pro project (`.logicx`): tempo and meter maps, markers, tracks with fader and pan, audio and MIDI regions, take folders as fixed lanes, plug-ins listed in the track notes. Not converted: plug-in state, automation, routing and summing-stack nesting, colours, mute and solo, Flex |
| `daw-convert-interchange` | library | AAF and DAWproject |

Each source crate reads its format with the reader in [`../import`](../import/README.md)
(`ableton`, `pro-tools`, `logic`, `interchange`) and writes `.rpp` text through `rpp`'s
builder. They map a reader's types straight to the builder: there is no
neutral session model between the two, because the existing conversions
never had one. What they have in common is `daw-convert-rpp`.

`daw-convert` depends on every source crate (each is a feature, all on by
default); the source crates depend on `daw-convert-rpp`, never on
`daw-convert`.

The command is `daw-convert convert <input> <output.rpp>` (`apps/daw-convert-cli`).

This was the `project-conversion` crate, split by source DAW.
