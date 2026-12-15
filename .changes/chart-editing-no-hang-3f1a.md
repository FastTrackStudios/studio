---
"chart-apply" = "none"
"chart-editing" = "none"
---

chart-editing's tests no longer hang: they gave a constant id source, and laying a chart asks for several new ids. chart-apply now panics when `fresh` repeats an id instead of spinning. An edit writes the chart folder's whole-chart item in place, as it already did for the chord item.
