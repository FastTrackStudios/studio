---
"rpp" = "minor"
"rpp-to-project" = "minor"
"plugin-host" = "minor"
"vst3-host" = "patch"
"studio-engine" = "minor"
---

A REAPER project's plug-ins open as themselves, with their settings: a VST3 by the class id REAPER's header names (it was looked up by its file and never found), a VST3's or CLAP's saved state decoded out of REAPER's chunk into the bytes its host loads (`rpp::plugin_state`, `plugin_host::State::vst3`), and the engine loads a hosted block's state when it makes the instance (it never did). REAPER 7's FX containers play their effects in the chain, in order, bypassed with the container, instead of being left out with everything in them.
