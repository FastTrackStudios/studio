---
"rpp" = "minor"
"rpp-to-project" = "minor"
"project-to-rpp" = "minor"
---

A hardware output's envelopes come in from REAPER and go back out to it (#1127). `rpp` reads `HWVOLENV`, `HWPANENV` and `HWMUTEENV` and knows which `HWOUT` line each one follows (`Envelope::hardware_output`). The import puts them on the output's send, as it does with a receive's. The export writes them straight after the output's `HWOUT` line, as REAPER does. Opened in REAPER, a project written this way has the same points, shapes and curves on the output as REAPER's own file.
