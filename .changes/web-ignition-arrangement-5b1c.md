---
"ignition-arrangement" = "minor"
"studio" = "patch"
"studio-web" = "minor"
"launcher-view" = "minor"
"theme-widget" = "minor"
---

Ignition on a laptop's web page draws the desktop's arrangement under the stage: the song's sections and markers, the reference lane and the lighting lanes (`ignition-arrangement`, now shared by both apps), played and sought by the page's song. The web's own transport-and-progress bar there (`ArrangementBar`), which repeated the progress bar at the top, is gone. Over the page, the desktop's title bar (setlist-bar's `SetlistTitle`): the set's switcher, its songs as tabs, the arrows and the navigator; the foot then has no set button, as on the desktop. A theme page (`theme-widget`'s `Page`, which the title bar's tabs are drawn with) now draws in a browser too, in a canvas of its own (`web-canvas`); before, it was a Blitz-only widget and a page using it panicked in dioxus-web.
