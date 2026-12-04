# engine

The engine process, serving its actions over HTTP and MCP, and the command line that talks to it.

```bash
cargo run -p engine -- serve --output offline     # listens on 127.0.0.1:7410
cargo run -p engine -- status                     # a client of that engine (STUDIO_ENGINE)
```

`serve` takes `--addr` (default `127.0.0.1:7410`), `--output card|offline`, `--block <frames>` and `--dmx network` (the lights go out as sACN or Art-Net once a universe is patched with `dmx_output.add_output`). The rest of the command line is in `src/main.rs`.

## MCP

Point an MCP client at `http://127.0.0.1:7410/mcp` (MCP over HTTP: one JSON-RPC request, one JSON answer; `initialize`, `tools/list`, `tools/call`). The tools:

- every action in `actions::CATALOG`, by its bare name (`add_track`, `edit_lighting`, `frame`), its input the action's fields from its contract's schema, marked read-only or destructive;
- `new`, `open`, `save`, `import`: session folders and files on the engine's machine;
- `batch`: several actions as one undo step, all or nothing;
- `render {seconds}`: run the engine on that far (an offline engine's time moves only while it renders);
- `status`: the playhead, the tempo, the project's size, the device.

Not there yet (#1015): a stdio transport, and tool sets: the list is one flat list of about 700 tools.

## Lighting over MCP

An agent lights a rig and reads back what the rig got with `lights_read`:

- `frame {universe?, bytes?}`: every patched fixture's level, colour, pan, tilt and strobe level, as worked out from the bytes the engine last sent and the patch (and the universes' bytes with `bytes`); `null` with no lighting.
- `picture {width, height}`: the stage from above as a base64 PNG (1 to 4096 pixels each way).

The whole walk (a fixture type, two pars patched, hung and grouped, a colour in the show's library, a lighting item with one lane and one clip, play, read back) is the test `an_agent_lights_a_rig_over_mcp_and_reads_it_back` in `tests/engine.rs`, and the same walk against a real-time engine sending sACN to this machine is `examples/light_a_rig.sh`:

```bash
devenv shell -- apps/engine/examples/light_a_rig.sh target/light-a-rig.png
```

It prints `lights_read.frame` (both pars red at half) and writes the stage picture to `target/light-a-rig.png`.
