// The stage desk on KDE (KWin 6): each of Studio's stage-desk windows
// (`studio --stage-desk`, titled "Studio — Stage left/middle/right") put
// fullscreen on its monitor, now and whenever one opens again. Loaded at
// run time over D-Bus (`just stage-desk-place`); it changes no setting and
// is gone when unloaded or when the session ends.
//
// The monitors are named as this desk's (`kscreen-doctor -o`): the left
// one portrait, DP-5; the middle one, DP-4; the right one, DP-3. A
// window whose monitor isn't connected is left where it opened: the other
// windows are still placed, and nothing is lost (Studio's windows keep
// their screensets whichever monitor they're on).

const PLACES = {
    "Studio — Stage left": "DP-5",
    "Studio — Stage middle": "DP-4",
    "Studio — Stage right": "DP-3",
};

function place(window) {
    const output = PLACES[window.caption];
    if (!output) {
        return;
    }
    const screen = workspace.screens.find((s) => s.name === output);
    if (!screen) {
        print("stage desk: no monitor " + output + " for " + window.caption + ": left where it is");
        return;
    }
    window.fullScreen = false;
    window.frameGeometry = screen.geometry;
    window.fullScreen = true;
    print("stage desk: " + window.caption + " on " + output);
}

workspace.windowList().forEach(place);
workspace.windowAdded.connect(place);
// A title set after the window maps (Studio names its pop-outs as they open).
workspace.windowList().forEach((window) => window.captionChanged.connect(() => place(window)));
workspace.windowAdded.connect((window) => window.captionChanged.connect(() => place(window)));
