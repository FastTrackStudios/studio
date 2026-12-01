# The arrangement, gesture by gesture

One clip per pointer gesture, made by `just interactions` from `apps/showcase/interactions.styx`: real pointer and modifier events through the view, the held keys in the key badge. *Not yet* is a gesture the view can't do yet (the run says why); *no clip* is one listed by the view or the mouse map with no clip written.

8 of 25 gestures done.

| clip | gesture | binding | |
|---|---|---|---|
| ![marquee selection](studio/marquee-selection.gif) | marquee selection [ableton](ableton/marquee-selection.gif) [pro-tools](pro-tools/marquee-selection.gif) | drag on empty arrange space | **not yet**: expected the selected item Kick Intro: "the selected item Kick Intro" isn't on screen (looked for `[data-item][data-item-name=Kick Intro][data-selected=true]`) |
| ![time selection](studio/time-selection.gif) | time selection [ableton](ableton/time-selection.gif) [pro-tools](pro-tools/time-selection.gif) | drag in the ruler | **not yet**: step 1 (drag in the ruler): the gesture changed nothing (no document, presence or view change) |
| ![time selection in the lanes](studio/time-selection-in-the-lanes.gif) | time selection in the lanes [ableton](ableton/time-selection-in-the-lanes.gif) [pro-tools](pro-tools/time-selection-in-the-lanes.gif) | drag on empty lane space | done |
| ![razor area](studio/razor-area.gif) | razor area [ableton](ableton/razor-area.gif) [pro-tools](pro-tools/razor-area.gif) | ctrl+drag | **not yet**: expected the razor area on track Snare: no view names "the razor area on track Snare" (22 names known) |
| ![razor areas added](studio/razor-areas-added.gif) | razor areas added [ableton](ableton/razor-areas-added.gif) [pro-tools](pro-tools/razor-areas-added.gif) | ctrl+drag, then shift+ctrl+drag | **not yet**: expected the razor area on track Kick: no view names "the razor area on track Kick" (22 names known) |
| ![razor move](studio/razor-move.gif) | razor move [ableton](ableton/razor-move.gif) [pro-tools](pro-tools/razor-move.gif) | drag a razor area | **not yet**: step 2 (drag it: its contents move): no view names "the razor area on track Bass" (22 names known) |
| ![razor copy](studio/razor-copy.gif) | razor copy [ableton](ableton/razor-copy.gif) [pro-tools](pro-tools/razor-copy.gif) | drag a razor area, alt pressed while dragging | **not yet**: step 2 (drag it, alt pressed halfway: a copy): no view names "the razor area on track Bass" (22 names known) |
| ![item move](studio/item-move.gif) | item move [ableton](ableton/item-move.gif) [pro-tools](pro-tools/item-move.gif) | drag an item's body | done |
| ![item move to another track](studio/item-move-to-another-track.gif) | item move to another track [ableton](ableton/item-move-to-another-track.gif) [pro-tools](pro-tools/item-move-to-another-track.gif) | drag an item onto another track | done |
| ![item copy-drag](studio/item-copy-drag.gif) | item copy-drag [ableton](ableton/item-copy-drag.gif) [pro-tools](pro-tools/item-copy-drag.gif) | ctrl+drag an item | **not yet**: expected 2 of the item Bass Intro, 1 on screen |
| ![item trim start](studio/item-trim-start.gif) | item trim start [ableton](ableton/item-trim-start.gif) [pro-tools](pro-tools/item-trim-start.gif) | drag an item's left edge | **not yet**: step 1 (trim the start): no view names "the left edge of the item Bass Intro" (22 names known) |
| ![item trim end](studio/item-trim-end.gif) | item trim end [ableton](ableton/item-trim-end.gif) [pro-tools](pro-tools/item-trim-end.gif) | drag an item's right edge | **not yet**: step 1 (trim the end): no view names "the right edge of the item Bass Intro" (22 names known) |
| ![fade in](studio/fade-in.gif) | fade in [ableton](ableton/fade-in.gif) [pro-tools](pro-tools/fade-in.gif) | drag an item's top-left corner | **not yet**: step 1 (drag the fade-in handle): no view names "the fade-in handle of the item Bass Intro" (22 names known) |
| ![item select](studio/item-select.gif) | item select [ableton](ableton/item-select.gif) [pro-tools](pro-tools/item-select.gif) | click an item | done |
| ![item add to selection](studio/item-add-to-selection.gif) | item add to selection [ableton](ableton/item-add-to-selection.gif) [pro-tools](pro-tools/item-add-to-selection.gif) | ctrl+click an item | **not yet**: expected the selected item Kick Intro: "the selected item Kick Intro" isn't on screen (looked for `[data-item][data-item-name=Kick Intro][data-selected=true]`) |
| ![split at the edit cursor](studio/split-at-the-edit-cursor.gif) | split at the edit cursor [ableton](ableton/split-at-the-edit-cursor.gif) [pro-tools](pro-tools/split-at-the-edit-cursor.gif) | s | done |
| ![snap off while dragging](studio/snap-off-while-dragging.gif) | snap off while dragging [ableton](ableton/snap-off-while-dragging.gif) [pro-tools](pro-tools/snap-off-while-dragging.gif) | shift held while dragging | done |
| ![seek](studio/seek.gif) | seek [ableton](ableton/seek.gif) [pro-tools](pro-tools/seek.gif) | click the ruler | done |
| ![zoom about the pointer](studio/zoom-about-the-pointer.gif) | zoom about the pointer [ableton](ableton/zoom-about-the-pointer.gif) [pro-tools](pro-tools/zoom-about-the-pointer.gif) | ctrl+wheel | done |
| ![scroll](studio/scroll.gif) | scroll [ableton](ableton/scroll.gif) [pro-tools](pro-tools/scroll.gif) | wheel | **not yet**: step 1 (wheel): the gesture changed nothing (no document, presence or view change) |
| ![track reorder](studio/track-reorder.gif) | track reorder [ableton](ableton/track-reorder.gif) [pro-tools](pro-tools/track-reorder.gif) | drag a track by its number | **not yet**: step 1 (drag Bass above Kick): no view names "the number of track Bass" (22 names known) |
| ![envelope point add](studio/envelope-point-add.gif) | envelope point add [ableton](ableton/envelope-point-add.gif) [pro-tools](pro-tools/envelope-point-add.gif) | shift+click an envelope | **not yet**: step 1 (shift+click the envelope): no view names "the volume lane of track Bass at bar 2" (22 names known) |
| ![envelope point drag](studio/envelope-point-drag.gif) | envelope point drag [ableton](ableton/envelope-point-drag.gif) [pro-tools](pro-tools/envelope-point-drag.gif) | drag an envelope point | **not yet**: step 1 (drag the point): no view names "the first point of the volume lane of track Bass" (22 names known) |
| ![comp swipe](studio/comp-swipe.gif) | comp swipe [ableton](ableton/comp-swipe.gif) [pro-tools](pro-tools/comp-swipe.gif) | drag on a take lane | **not yet**: step 1 (swipe take 2): no view names "lane 2 of track Vocal at bar 2" (22 names known) |
|  | envelope lane resize  | drag an envelope lane's bottom edge | no clip (the view's gestures) |

## The mouse map's arrangement bindings (128)

From the default profile (`key-profiles`, `fasttrackstudio/mouse-profile.styx`): each is a gesture the arrangement is meant to have. A clip above covers some; the rest are gaps.

<details><summary>All 128 bindings</summary>

| context | modifiers | does |
|---|---|---|
| MM_CTX_AREASEL_EDGE | `<C->` | Move edges |
| MM_CTX_AREASEL_EDGE | `<S-C->` | Move edges |
| MM_CTX_AREASEL_EDGE | `<C-A->` | Move edges |
| MM_CTX_AREASEL_EDGE | `<S-C-A->` | Move edges |
| MM_CTX_AREASEL_ENV | `<S->` | Move or tilt envelope vertically |
| MM_CTX_AREASEL_ENV | `<A->` | Move or tilt envelope vertically |
| MM_CTX_AREASEL_ENV | `<S-A->` | Move or tilt envelope vertically |
| MM_CTX_AREASEL_ENV | `<S-C-A->` | Move or tilt envelope vertically |
| MM_CTX_ARRANGE_MMOUSE | `none` | Hand scroll (pan around) |
| MM_CTX_ARRANGE_MMOUSE | `<S-C->` | Jog audio |
| MM_CTX_ARRANGE_MMOUSE | `<S-C-A->` | Jog audio |
| MM_CTX_ARRANGE_MMOUSE_CLK | `<S->` | Move edit cursor ignoring snap |
| MM_CTX_ARRANGE_MMOUSE_CLK | `<S-C->` | Move edit cursor ignoring snap |
| MM_CTX_ARRANGE_MMOUSE_CLK | `<A->` | Move edit cursor ignoring snap |
| MM_CTX_ARRANGE_MMOUSE_CLK | `<S-A->` | Move edit cursor ignoring snap |
| MM_CTX_ARRANGE_MMOUSE_CLK | `<C-A->` | Move edit cursor ignoring snap |
| MM_CTX_ARRANGE_MMOUSE_CLK | `<S-C-A->` | Move edit cursor ignoring snap |
| MM_CTX_CROSSFADE | `<C-A->` | Move both fades |
| MM_CTX_CROSSFADE_DBLCLK | `<S->` | Open crossfade editor |
| MM_CTX_CROSSFADE_DBLCLK | `<C->` | Open crossfade editor |
| MM_CTX_CROSSFADE_DBLCLK | `<S-C->` | Open crossfade editor |
| MM_CTX_CROSSFADE_DBLCLK | `<S-A->` | Open crossfade editor |
| MM_CTX_CROSSFADE_DBLCLK | `<C-A->` | Open crossfade editor |
| MM_CTX_CROSSFADE_DBLCLK | `<S-C-A->` | Open crossfade editor |
| MM_CTX_CURSORHANDLE | `<S->` | Jog audio |
| MM_CTX_CURSORHANDLE | `<S-C->` | Jog audio |
| MM_CTX_CURSORHANDLE | `<S-A->` | Jog audio |
| MM_CTX_CURSORHANDLE | `<S-C-A->` | Jog audio |
| MM_CTX_ENVCP_DBLCLK | `<S->` | Select/unselect all envelope points |
| MM_CTX_ENVCP_DBLCLK | `<C->` | Select/unselect all envelope points |
| MM_CTX_ENVCP_DBLCLK | `<S-C->` | Select/unselect all envelope points |
| MM_CTX_ENVCP_DBLCLK | `<A->` | Select/unselect all envelope points |
| MM_CTX_ENVCP_DBLCLK | `<S-A->` | Select/unselect all envelope points |
| MM_CTX_ENVCP_DBLCLK | `<C-A->` | Select/unselect all envelope points |
| MM_CTX_ENVCP_DBLCLK | `<S-C-A->` | Select/unselect all envelope points |
| MM_CTX_ENVLANE_DBLCLK | `<S->` | Action 0 m |
| MM_CTX_ENVLANE_DBLCLK | `<C->` | Action 0 m |
| MM_CTX_ENVLANE_DBLCLK | `<S-C->` | Action 0 m |
| MM_CTX_ENVLANE_DBLCLK | `<A->` | Action 0 m |
| MM_CTX_ENVLANE_DBLCLK | `<S-A->` | Action 0 m |
| MM_CTX_ENVLANE_DBLCLK | `<C-A->` | Action 0 m |
| MM_CTX_ENVLANE_DBLCLK | `<S-C-A->` | Action 0 m |
| MM_CTX_ENVPT | `<S-A->` | Move envelope point |
| MM_CTX_ENVPT_DBLCLK | `<S->` | Reset point to default value |
| MM_CTX_ENVPT_DBLCLK | `<S-C->` | Reset point to default value |
| MM_CTX_ENVPT_DBLCLK | `<A->` | Reset point to default value |
| MM_CTX_ENVPT_DBLCLK | `<S-A->` | Reset point to default value |
| MM_CTX_ENVPT_DBLCLK | `<C-A->` | Reset point to default value |
| MM_CTX_ENVPT_DBLCLK | `<S-C-A->` | Reset point to default value |
| MM_CTX_ENVSEG | `<S-C-A->` | Move envelope segment ignoring time selection |
| MM_CTX_ITEM | `<A->` | Copy item |
| MM_CTX_ITEM | `<S-A->` | Copy item ignoring snap |
| MM_CTX_ITEM_CLK | `<S-A->` | Extend razor edit area |
| MM_CTX_ITEM_CLK | `<S-C-A->` | Select item and move edit cursor |
| MM_CTX_ITEM_DBLCLK | `<S-C->` | MIDI: open in editor, Subprojects: open project, Audio: show media item properties |
| MM_CTX_ITEM_DBLCLK | `<S-C-A->` | MIDI: open in editor, Subprojects: open project, Audio: show media item properties |
| MM_CTX_ITEMEDGE | `none` | Move edge |
| MM_CTX_ITEMEDGE | `<S->` | Move edge ignoring snap |
| MM_CTX_ITEMFADE_DBLCLK | `<S->` | Open crossfade editor |
| MM_CTX_ITEMFADE_DBLCLK | `<C->` | Open crossfade editor |
| MM_CTX_ITEMFADE_DBLCLK | `<S-C->` | Open crossfade editor |
| MM_CTX_ITEMFADE_DBLCLK | `<A->` | Open crossfade editor |
| MM_CTX_ITEMFADE_DBLCLK | `<S-A->` | Open crossfade editor |
| MM_CTX_ITEMFADE_DBLCLK | `<C-A->` | Open crossfade editor |
| MM_CTX_ITEMFADE_DBLCLK | `<S-C-A->` | Open crossfade editor |
| MM_CTX_ITEMLOWER | `none` | Select razor edit area |
| MM_CTX_ITEMLOWER | `<S->` | Select razor edit area ignoring snap |
| MM_CTX_ITEMLOWER | `<C->` | Add to razor edit area |
| MM_CTX_ITEMLOWER | `<S-C->` | Add to razor edit area ignoring snap |
| MM_CTX_ITEMLOWER | `<A->` | Select razor edit area |
| MM_CTX_ITEMLOWER | `<S-A->` | Select razor edit area |
| MM_CTX_ITEMLOWER | `<C-A->` | Select razor edit area |
| MM_CTX_ITEMLOWER | `<S-C-A->` | Select razor edit area |
| MM_CTX_ITEMLOWER_CLK | `none` | Select item and move edit cursor |
| MM_CTX_ITEMLOWER_CLK | `<S->` | Add a range of items to selection, if already selected extend time selection |
| MM_CTX_ITEMLOWER_CLK | `<C->` | Toggle item selection |
| MM_CTX_ITEMLOWER_CLK | `<S-C->` | Select item and move edit cursor ignoring snap |
| MM_CTX_ITEMLOWER_CLK | `<A->` | Select item ignoring grouping |
| MM_CTX_ITEMLOWER_CLK | `<S-A->` | Extend razor edit area |
| MM_CTX_ITEMLOWER_CLK | `<C-A->` | Add stretch marker |
| MM_CTX_ITEMLOWER_CLK | `<S-C-A->` | Select item and move edit cursor |
| MM_CTX_ITEMLOWER_DBLCLK | `none` | MIDI: open in editor, Subprojects: open project, Audio: show media item properties |
| MM_CTX_ITEMLOWER_DBLCLK | `<S->` | Set time selection to item |
| MM_CTX_ITEMLOWER_DBLCLK | `<C->` | Set loop points to item |
| MM_CTX_ITEMLOWER_DBLCLK | `<S-C->` | MIDI: open in editor, Subprojects: open project, Audio: show media item properties |
| MM_CTX_ITEMLOWER_DBLCLK | `<A->` | Open media item in external editor |
| MM_CTX_ITEMLOWER_DBLCLK | `<S-A->` | Show take list |
| MM_CTX_ITEMLOWER_DBLCLK | `<C-A->` | Show take props list |
| MM_CTX_ITEMLOWER_DBLCLK | `<S-C-A->` | MIDI: open in editor, Subprojects: open project, Audio: show media item properties |
| MM_CTX_ITEMSTRETCHMARKER_DBLCLK | `<S->` | Reset stretch marker rate to 1.0 |
| MM_CTX_ITEMSTRETCHMARKER_DBLCLK | `<S-C->` | Reset stretch marker rate to 1.0 |
| MM_CTX_ITEMSTRETCHMARKER_DBLCLK | `<A->` | Reset stretch marker rate to 1.0 |
| MM_CTX_ITEMSTRETCHMARKER_DBLCLK | `<S-A->` | Reset stretch marker rate to 1.0 |
| MM_CTX_ITEMSTRETCHMARKER_DBLCLK | `<C-A->` | Reset stretch marker rate to 1.0 |
| MM_CTX_ITEMSTRETCHMARKER_DBLCLK | `<S-C-A->` | Reset stretch marker rate to 1.0 |
| MM_CTX_MARKER_REGIONEDGE | `<C->` | Move project marker/region edge |
| MM_CTX_MARKER_REGIONEDGE | `<S-C->` | Move project marker/region edge |
| MM_CTX_MARKER_REGIONEDGE | `<A->` | Move project marker/region edge |
| MM_CTX_MARKER_REGIONEDGE | `<S-A->` | Move project marker/region edge |
| MM_CTX_MARKER_REGIONEDGE | `<C-A->` | Move project marker/region edge |
| MM_CTX_MARKER_REGIONEDGE | `<S-C-A->` | Move project marker/region edge |
| MM_CTX_MARKERLANES | `<S-C->` | Hand scroll |
| MM_CTX_MARKERLANES | `<S-A->` | Hand scroll |
| MM_CTX_MARKERLANES | `<C-A->` | Hand scroll |
| MM_CTX_MARKERLANES | `<S-C-A->` | Hand scroll |
| MM_CTX_RULER | `<S-A->` | Move loop points ignoring snap |
| MM_CTX_RULER_CLK | `<S-A->` | Move edit cursor |
| MM_CTX_RULER_CLK | `<S-C-A->` | Move edit cursor |
| MM_CTX_RULER_DBLCLK | `<S->` | Set loop points to region |
| MM_CTX_RULER_DBLCLK | `<S-C->` | Set loop points to region |
| MM_CTX_RULER_DBLCLK | `<S-A->` | Set loop points to region |
| MM_CTX_RULER_DBLCLK | `<C-A->` | Set loop points to region |
| MM_CTX_RULER_DBLCLK | `<S-C-A->` | Set loop points to region |
| MM_CTX_TCP_DBLCLK | `<S-C->` | Select all media items on track |
| MM_CTX_TCP_DBLCLK | `<A->` | Select all media items on track |
| MM_CTX_TCP_DBLCLK | `<S-A->` | Select all media items on track |
| MM_CTX_TCP_DBLCLK | `<C-A->` | Select all media items on track |
| MM_CTX_TCP_DBLCLK | `<S-C-A->` | Select all media items on track |
| MM_CTX_TRACK | `none` | Marquee select items |
| MM_CTX_TRACK | `<S->` | Marquee add to item selection |
| MM_CTX_TRACK | `<C->` | Draw empty MIDI item on same track |
| MM_CTX_TRACK | `<S-C->` | Draw empty MIDI item on same track ignoring snap |
| MM_CTX_TRACK | `<A->` | Marquee zoom |
| MM_CTX_TRACK | `<S-A->` | Marquee select items |
| MM_CTX_TRACK_CLK | `none` | Deselect all items |
| MM_CTX_TRACK_CLK | `<S->` | Deselect all items and move edit cursor |
| MM_CTX_TRACK_CLK | `<S-A->` | Deselect all items and move edit cursor ignoring snap |
| MM_CTX_TRACK_CLK | `<S-C-A->` | Deselect all items |

</details>
