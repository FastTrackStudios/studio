# Session settings

Open **View → Settings** with **Ctrl+,** or **⌘,**. Add Shift to go straight to Audio. Reopening Settings in the same run returns to the last section. In a narrow window, use **Sections** to show the list. Type part of a control name in Search. Enter selects the section, Escape clears the search. Use Tab to move between controls. Double-click a switch or segment to restore its default. **Reset page** affects the current section.

## What changes

| Section | Controls |
| --- | --- |
| General | Open the last available song or Home when starting Session without a file. Stop returns to the playback start by default or leaves the cursor in place. Export or import device settings. |
| Audio | Select the output and recording input, sample rate, buffer size and Buffer Guard. Device and buffer changes can interrupt playback. Sample rate, guard depth and guard block size take effect when Session next starts. Seek pre-roll belongs to the current song. |
| MIDI | Enable input or output ports and choose clock and transport independently. Session remembers choices by port ID, including disconnected ports. |
| Editing | Choose which point stays still during horizontal or vertical zoom. Dragging at the edge normally scrolls. Enable drag zoom for either direction to zoom out instead. |
| Keyboard & Mouse | Open the Action List to choose bindings or preview and import REAPER keyboard and mouse configuration files. |
| Appearance | Show a line under the pointer and set the meter update rate. The default is 60 Hz. |
| Plug-ins | Inspect the default search paths, add full folder paths and rescan CLAP and VST3 bundles. The scan lists failed bundles with reasons. |
| Export | Choose how to handle a plug-in that stops processing during an offline print. |
| Devices & Sharing | Allow following, identify connected peers, reveal the pass or replace it. Available when the app hosts the show link. |
| Privacy | Control usage and crash reporting for this installation. Environment overrides are shown here. |

## When a plug-in stops

**Warn me** is the default. A warning names the plug-in, track and song position. Choose **Cancel** within six seconds to stop the print. Otherwise it continues with the affected slot bypassed. **Stop the export** stops at the first failure. **Finish and report** continues without prompting.

Check the file's `losses` before using a print. Positions are seconds in the source song. A shared stem pass lists the affected tracks on the files from that pass. Album preparation carries losses into the album and individual master JSON reports. A freeze with losses has a `.wav.losses.txt` file beside the WAV and a note on the frozen item. An effect missing before rendering is a separate availability issue.

## Following

Following is on by default. The show link listens on TCP port 47711 unless `STUDIO_SHOW_PORT` selects another port. Turning it off disconnects followers and releases the listener. **New pass** disconnects followers and replaces the credential. Give the new pass only to the devices you want to follow. The current protocol identifies connections by peer number. The show link is separate from collaborative document sharing. `STUDIO_SHOW_LINK=0` forces it off. An explicit nonzero value forces it on.

## Transfer and automation

General exports a new Styx file to an absolute path. Choose an unused filename. Import reads a complete export and replaces machine preferences. It can reopen audio devices. Machine preferences live in the existing `device.styx` file under Studio's config directory. The store keeps a recovery copy beside it and preserves unreadable content before writing again. Song settings, credentials and installation-wide telemetry consent stay outside the export.

Start `session mcp --tools window` and call `studio_settings` (the served `studio.settings` operation). Send one change at a time. Device preferences are independent of song undo history.

| Arguments | Result |
| --- | --- |
| `{}` | Read device preferences, link status, peer IDs and pending export warnings. |
| `{"open_home":true}` | Start at Home. |
| `{"sample_rate":44100}` | Request 44.1 kHz on the next audio start. Use 0 for the device default. |
| `{"plugin_folders":["/absolute/path"]}` | Replace additional search folders. Use an empty array to clear them. |
| `{"stop":"stay"}` | Leave the cursor in place on stop. Use `return` to restore the default. |
| `{"display":{"meter_hz":30,"pointer_line":true}}` | Change only those display fields. Zoom anchors are numbered from 0 in the order shown. |
| `{"plugin_failure":"warn"}` | Choose `warn`, `stop` or `report`. |
| `{"cancel_warning":1}` | Cancel the print associated with pending warning 1. |
| `{"following":false}` | Disconnect followers and close the show listener. |
| `{"new_pass":true}` | Rotate the credential. The reply never includes the pass. |
| `{"rescan":true}` | Scan for plug-ins and return the count, failures and blocked IDs. |
| `{"export":true}` | Return the complete device file as text. Supply that text as the value of `import` to restore it. |
