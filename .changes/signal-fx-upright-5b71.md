---
"signal-live-view" = "minor"
---

When the window is taller than the main area is wide (a phone or an iPad held upright, or a narrow web view), the FX row stands upright. It takes 0.6 of the window's height, kept between 420 and 620 pt, and folds its panel into the header strip, so a face gets a tall box and its portrait version. `face_box_in(main_width, window_h)` gives that box; `face_box(main_width)` keeps the wide-window row.
