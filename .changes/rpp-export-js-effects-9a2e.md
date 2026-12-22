---
"project-to-rpp" = "minor"
---

A project written as a REAPER project keeps its tracks' JS effects. Each chain made only of JS effects goes into its `<FXCHAIN>`, as REAPER saves one: each effect's slider line and what its `@serialize` wrote, on or bypassed, online or offline, and the chain itself on or off. A chain holding any other plug-in is listed as not written, whole. A project REAPER saved with JS effects, read and written back, renders in REAPER sample for sample as REAPER's own file does.
