# engine

**Engine process and its command line.** Current. `just engine` runs it; `apps/studio/engine-assembly` is the assembly it is built from, not this process.

The engine process, serving its actions over HTTP and MCP, and the command line that talks to it.

```bash
cargo run -p engine -- serve --output offline     # listens on 127.0.0.1:7410
cargo run -p engine -- status                     # a client of that engine (STUDIO_ENGINE)
```

`serve` takes `--addr` (default `127.0.0.1:7410`; one other computers can reach needs `--token-file <file>`, whose text each request then brings as `Authorization: Bearer …`: [`SECURITY.md`](../../../features/session/SECURITY.md); the command line brings the one in `STUDIO_ENGINE_TOKEN_FILE`), `--output card|offline`, `--block <frames>` `--dmx network` (the lights go out as sACN or Art-Net once a universe is patched with `dmx_output.add_output`) and `--plugins <folders>` (third-party plug-ins hosted: CLAP ones from those folders, joined as `PATH` is, VST3 ones from the system's VST3 folders; without it every plug-in passes its sound through). The rest of the command line is in `src/main.rs`.

## MCP

`serve` answers MCP over streamable HTTP at `http://127.0.0.1:7410/mcp` (an `initialize` gives the session its `mcp-session-id`); `studio mcp` speaks stdio. The server is `features/control/agents/studio-mcp`: every action is a tool named `<contract>_<action>` (`track_add_track`, `lighting_item_edit_lighting`, `lights_read_frame`), in tool sets turned on with the `tools` tool, and `run` reaches any action by name. Beside them, what no action does yet is this binary's own (`Commands` in `src/http.rs`):

- `engine_open {path, prepare?}`, `engine_import {path}`: a session folder, a REAPER project or a description; session text as one undo step;
- `engine_render {seconds}`: run an offline engine on that far (its time moves only while it renders), the audio dropped;
- `engine_status`: the playhead, the tempo, the project's size, the device.

## Lighting over MCP

An agent lights a rig and reads back what the rig got with `lights_read`:

- `lights_read_frame {universe?, bytes?}`: every patched fixture's level, colour, pan, tilt and strobe level, as worked out from the bytes the engine last sent and the patch (and the universes' bytes with `bytes`); `null` with no lighting.
- `lights_read_picture {width, height}`: the stage from above as a base64 PNG (1 to 4096 pixels each way).
- `lights_read_safety`: what the safety rules hold back: panic, strobes off, and the flashes, levels and moving heads held in the last frame and since the engine started.

The whole walk (a fixture type, two pars patched, hung and grouped, a colour in the show's library, a lighting item with one lane and one clip, play, read back) is the test `an_agent_lights_a_rig_over_mcp_and_reads_it_back` in `tests/engine.rs`, and the same walk against a real-time engine sending sACN to this machine is `examples/light_a_rig.sh`:

```bash
devenv shell -- apps/studio/engine/examples/light_a_rig.sh target/light-a-rig.png   # PROFILE=dev for the debug build
```

It prints `lights_read.frame` (both pars red at half) and writes the stage picture to `target/light-a-rig.png`.
