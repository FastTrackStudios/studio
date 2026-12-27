---
"session-app" = "minor"
"studio" = "minor"
"studio-assembly" = "minor"
---

Print one hosted effect without opening a song. Run `session render-plugin --plugin format:id --state preset.bin --set "Gain=-3 dB" in.wav out.wav`. State and overrides are optional. Supply the host's binary state for the same plug-in and format, then any number of overrides by parameter name or ID using the plug-in's display units. Mono input feeds both sides. The stereo float WAV keeps the original rate and length, with reported latency removed. Choose a new output path.
