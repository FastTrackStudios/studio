---
"keyflow-pages" = "minor"
"keyflow-app" = "minor"
"notation-view" = "patch"
---

Keyflow is usable at phone width in a browser. Under 700 px wide (measured, and followed as a phone turns or a window is resized, not a platform's flag) the engraved chart is what's seen, laid out for the width; Home, the transport, the input mode, the tempo, meter and key, and the palette, Text and Inspector buttons are in two bars of 40 px buttons, and the palette, Text and Inspector open over the chart one at a time as a bottom sheet (`panel.close` closes it, as Escape does), the selected beat kept in sight above it. Between 700 and 1100 px the sidebars never take more of the window than the chart. In the browser the window is as tall as the visual viewport, so the sheet stays above an on-screen keyboard. `KeyflowWindow` takes `size` (the platform's first measure) in place of the `phone` prop.
