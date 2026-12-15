---
"plugin-audio" = "minor"
"clap-host" = "minor"
"vst3-host" = "minor"
"plugin-sandbox" = "minor"
"project-graph" = "minor"
"rpp" = "minor"
"rpp-to-project" = "minor"
"studio-engine" = "minor"
---

A hosted plug-in's sidechain is played: a send into a track's channels 3 and 4 reaches the sidechain input of each plug-in on it that listens (CLAP and VST3, in the engine or sandboxed). A REAPER project's plug-ins whose sidechain pins REAPER fed from those channels are marked so, through containers, as REAPER routes them.
