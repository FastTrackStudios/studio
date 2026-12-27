---
"loopback-carrier" = "patch"
"studio-engine" = "patch"
"studio-web" = "patch"
"studio" = "patch"
"studio-mcp" = "patch"
"routing-matrix" = "patch"
"view-test" = "patch"
"signal-model" = "patch"
"signal-view" = "patch"
"dynamics-dsp" = "patch"
"project-to-rpp" = "patch"
"block-faces" = "patch"
"plugin-faces" = "patch"
"signal-app" = "patch"
---

Release the engine when a window closes, close the loopback listener when a session ends and keep the live rig laid out when opening Setlists. Exercise the album, bounce and mastering limiter in the engine checks.
Signal’s Pitch Correction rack now has Speed, Humanise, Keep Vibrato, Amount, Mix and Output controls.
Shorter tool descriptions keep the Session server within its startup budget.
REAPER exports preserve take marker lengths and avoid duplicating a rating already covered by its source ranges.
A broken sample is silenced before it can poison the mastering limiter’s lookahead or meters.
