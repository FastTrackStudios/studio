---
"project" = "minor"
"timeline-view-model" = "minor"
---

Comping across an edit group (#865). A swipe on one track of an edit group, or a quick-swap (Alt+Down/Up) on it, comps every track of the group that has lanes, as one step. In each track's comp of the same name the gesture is done over what that track has there, with the same times and fades; what it had comped of its own outside the gesture stays. The comp is made (whole) where it's missing, and chosen when the gesture chose it. Each area takes from that track's own lane of the same take: the lane with the same id and name, else its one lane of that name. So the mics of a kit stay phase-locked. `ProjectState::comped_across_group` does it for any comping actions. It refuses with `LanesDiffer`, naming the tracks, when a track of the group lacks one of the takes; the gesture then comps its own track alone. Selected tracks of one group are swapped once, together.
