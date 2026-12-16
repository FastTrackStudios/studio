---
"playback" = "minor"
"desk-items" = "minor"
"show-cook" = "minor"
"ignition-library" = "patch"
---

A hit held on the desk stays at its peak for as long as it's held, and let go plays its fall-away from there: a flashed library effect's clip carries `hold`, which show-cook's trigger reads as `light_show::Trigger::hold`; its release is noted on the column (`ColumnState::released`) and fires the effect again from then, which lets the held one go. Default's hits are the washes' bump and the white flash.
