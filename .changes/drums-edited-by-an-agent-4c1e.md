---
"editing" = "minor"
"editing-engine" = "minor"
"edit-plan-dsp" = "minor"
"slicing-dsp" = "patch"
"edit-classes-dsp" = "minor"
"studio-mcp" = "minor"
"studio" = "minor"
---

A drum kit can be edited from start to end over the MCP and the command line: `edit_set_up_kit` finds the mics by name, `edit_detect` the hits (each drum with its own sensitivity), `edit_read_preview` says what a quantize would do before it is done, `edit_quantize_events` does it, `edit_read_judge` lists the places worth a listen, worst first. The new prompt `edit-drums` walks through it. Hits go to the lines a careful editor would pick (the written part where there is one), with swing, or to a groove from another track. A close double is kept a thirty-second apart, and drums struck almost together stay together.
