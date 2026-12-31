# Session settings

Open **View → Settings** with **Ctrl+,** or **⌘,**. Add Shift to go straight to Audio. Reopening Settings in the same run returns to the last section. In a narrow window, use **Sections** to show the list. Type part of a control name in Search. Enter selects the section, Escape clears the search. Use Tab to move between controls. Double-click a switch or segment to restore its default. **Reset page** affects the current section.

## What changes

| Section | Controls |
| --- | --- |
| General | Open the last available song or Home when starting Session without a file. Stop returns to the playback start by default or leaves the cursor in place. Set the recovery interval, folder, copies per song and undo depth. Export or import device settings. |
| Audio | Select the output and recording input, sample rate, buffer size and Buffer Guard. Device and buffer changes can interrupt playback. Sample rate, guard depth and guard block size take effect when Session next starts. Seek pre-roll belongs to the current song. |
| MIDI | Enable input or output ports and choose clock and transport independently. Session remembers choices by port ID, including disconnected ports. |
| Recording | Choose the file depth, take name, folder, low-space warning, input labels and monitoring for new tracks. Count-in, pre-roll and post-roll belong to the song. |
| Editing | Set snap, ripple, item double-click, split fades and crossfades. Choose which point stays still during horizontal or vertical zoom. Dragging at the edge normally scrolls. Enable drag zoom for either direction to zoom out instead. |
| Keyboard & Mouse | Open the Action List to choose bindings or preview and import REAPER keyboard and mouse configuration files. |
| Appearance | Show a line under the pointer and set the meter update rate. The default is 60 Hz. Choose the look each effect opens with when more than the factory's is installed. |
| Plug-ins | Inspect the default search paths, add full folder paths and rescan CLAP and VST3 bundles. The scan lists failed bundles with reasons. |
| Export | Set WAV or AIFF format, depth, sample rate, channels, dither, level, folder and file name for Render. Choose how to handle a plug-in that stops processing during an offline print. |
| Devices & Sharing | Allow following, identify connected peers, reveal the pass or replace it. Available when the app hosts the show link. |
| Privacy | Control usage and crash reporting for this installation. Environment overrides are shown here. |

## Recording

New takes still use **32-bit float WAV** by default. Choose 24-bit PCM to use three bytes per sample instead of four. PCM clips at full scale. Changing depth during a pass affects the next take. Both formats can share a comp.

Leave the folder blank for the song’s media folder or enter the full path of an existing folder. In the take name, `$track` expands to the track name. Session adds a number to avoid overwriting another take. The free-space warning estimates time on the recording volume using the armed audio channels and sample depth. The default threshold is one minute.

Open an input in Audio to name its channels. Clear an alias to see the hardware name again. Monitoring defaults apply when adding tracks in the arrangement. Auto monitors the armed input except during playback. Changing this setting leaves existing strips alone.

Count-in enables pre-roll so the click has time to sound. Set the lead and tail in bars. These timing changes use the same song actions as the transport and can be undone.

## Editing and rendering

The initial snap and ripple choices can be overridden in the arrangement. Choose **Select only** to keep a double-click from opening the item editor. Split fades apply to the two cut edges and shorten to fit short pieces. They start off. The crossfade command starts at 10 ms. Automatic crossfades use the actual overlap when moving or copying items. Both use the selected shape.

New Render setups start with stereo 24-bit WAV at 48 kHz, as mixed. AIFF supports 16-, 24- and 32-bit PCM. Switching from float to AIFF selects 24-bit PCM. Pick the streaming target for −14 LUFS with a −1 dBTP ceiling, or peak normalization for −1 dBFS. Triangular dither applies at the final integer conversion. Float output skips it. Render uses `Renders` and `$project` by default and accepts `$track`, `$tracknumber` and `$region`. Changing a setup inside Render leaves the saved defaults alone.

## Recovery

Autosave starts off. When enabled, Session periodically writes changed, named songs to **Backups** inside the song folder or to the full path you choose. Each snapshot has its own folder. Open its `.session` file to recover it. The snapshot references the original media, so keep those files available. The default retention is ten copies per song. Manual saves and the undo history are separate. The undo limit starts at 100 steps.

If you close a song while its drive is unavailable, **Wait** leaves the song open and Session keeps trying. **Save a copy elsewhere** writes the current song into a new folder on the drive you choose. The copy links to the original recordings. It contains no undo history. **Close anyway** asks for confirmation because changes since the last successful write can be lost.

During system shutdown, Session tries to keep an outstanding edit in the local state folder under `Session/Recovery` when that folder is on a separate volume. The shutdown log names the song and recovery folder. To try a retained record, close Session, duplicate the original song folder, then copy the hidden `.session-pending` file into that duplicate and open it. Keep any existing pending file separate. Session applies the record only to its exact base version and sets a conflicting record aside.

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
| `{"recording":{"pcm24":true,"pattern":"Live $track","warn_minutes":5,"monitor":1}}` | Record PCM, warn below five minutes and use Auto monitoring on new tracks. Monitoring values 0, 1 and 2 mean Off, Auto and On. |
| `{"recording":{"inputs":{"Interface 1":"Voice"}}}` | Replace the input alias map. |
| `{"editing":{"snap":true,"ripple":1,"fade_ms":5,"crossfade_ms":20,"shape":2,"auto_crossfade":true,"item_open":1}}` | Ripple one track and select on double-click. Shapes 0, 1 and 2 mean equal power, linear and S-curve. |
| `{"export_defaults":{"aiff":false,"sample":1,"rate":48000,"mono":false,"dither":true,"level":1,"folder":"Renders","pattern":"$project"}}` | Use 24-bit WAV and streaming level. Sample values 0 through 3 mean 16, 24, 32 and float. Levels 0 through 2 mean as mixed, streaming and peak. |
| `{"recovery":{"minutes":5,"copies":10,"folder":"","undo":100}}` | Keep ten snapshots per song. Use zero minutes to turn autosave off. |
| `{"open_home":true}` | Start at Home. |
| `{"start_here":true}` | Show the first run's "Start here" card again at the next start. `command.show_start_here` shows it now. |
| `{"sample_rate":44100}` | Request 44.1 kHz on the next audio start. Use 0 for the device default. |
| `{"plugin_folders":["/absolute/path"]}` | Replace additional search folders. Use an empty array to clear them. |
| `{"effect_looks":{"eq":"someone.eq.look"}}` | Open an effect with an installed look, for every slot that has no view of its own. `null` for one effect returns it to the factory look, `{"effect_looks":null}` returns all. |
| `{"stop":"stay"}` | Leave the cursor in place on stop. Use `return` to restore the default. |
| `{"display":{"meter_hz":30,"pointer_line":true,"mixer_master":false}}` | Change only those display fields. `mixer_master` shows the master strip by default. `command.toggle_mixer_master` toggles it independently of the arrangement. Zoom anchors are numbered from 0 in the order shown. |
| `{"plugin_failure":"warn"}` | Choose `warn`, `stop` or `report`. |
| `{"cancel_warning":1}` | Cancel the print associated with pending warning 1. |
| `{"following":false}` | Disconnect followers and close the show listener. |
| `{"new_pass":true}` | Rotate the credential. The reply never includes the pass. |
| `{"rescan":true}` | Scan for plug-ins and return the count, failures and blocked IDs. |
| `{"export":true}` | Return the complete device file as text. Supply that text as the value of `import` to restore it. |
