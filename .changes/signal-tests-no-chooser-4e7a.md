---
"signal-app" = "none"
"signal-live-view" = "patch"
"signal-assembly" = "none"
---

Signal's tests open as Signal now does (no start page: `Run::opened` waits for the rig's screen); the rig chooser is opened from the foot bar's Rigs, the follow test reads the mode bar at a phone's width, Program is shown through view.json, the section steps are the progress bar's. A hold-row switch's long press (the layout menu) is measured from press to release, with no timer running meanwhile: a pending timer could swallow a quick press.
