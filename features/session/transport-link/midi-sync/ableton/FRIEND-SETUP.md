# Let Studio follow your Ableton Live

Studio (on another computer) follows your Live set: it plays, stops and
seeks along with you, and can start and stop Live for you. You install one
small thing, once. You don't need Python, a terminal or any other software:
Live brings everything the script needs.

You need Ableton Live 11 or later, and both computers on the same network
(the same Wi-Fi, or a cable).

## 1. Get the installer

**Mac:** you were sent **Studio-Connect-Ableton.dmg** (Apple silicon and
Intel Macs alike). It is signed and notarized by Apple's check, so macOS
opens it without any warning or workaround. Double-click it.

**Windows:** you were sent `studio-connect-ableton-windows.zip`. Unzip it
(double-click it).

## 2. Run it

**Mac:** in the window that opens, double-click **Install Studio Link**. A
box says where it installed Studio Link and what to do next. (Nothing to
allow in Privacy & Security: it is signed.) You can eject the disk after.

**Windows:** double-click `studio-connect-ableton.exe`. If a blue
*"Windows protected your PC"* box appears, click **More info**, then
**Run anyway**. A window opens and says where it installed Studio Link;
it ends with *Press Enter to close*.

If you had installed it before, the old copy is kept in
`User Library/Studio Link backups`. Running it again is safe.

## 3. Restart Live and pick Studio Link

1. Quit Live and open it again. Live only finds new scripts when it starts.
2. Open **Settings** (Mac: *Live > Settings*; Windows: *Options > Preferences*)
   > **Link, Tempo & MIDI**.
3. In a free **Control Surface** slot, choose **Studio Link**. Leave its
   **Input** and **Output** set to **None**.

## 4. Send your address

Send the person running Studio this computer's IP address:

- **Mac:** *System Settings > Wi-Fi* (or *Network*) > **Details…** next to
  your network: the **IP address** (for example `192.168.1.23`).
- **Windows:** *Settings > Network & internet* > **Properties** of your
  connection: the **IPv4 address**.

That's all. They connect from their side; you'll see Live start and stop
when they press play in Studio.

If your firewall asks whether Live may accept incoming network
connections, click **Allow**. Studio Link listens on UDP port 9001 (or,
if something else has it, the first free of 47201-47203; Live's status bar
and Log.txt say which; Studio finds it on whichever it took) and sends to
Studio's port 9000.

## To remove it

Run it again from a terminal with `--uninstall` (Mac:
`./studio-connect-ableton --uninstall`; Windows:
`studio-connect-ableton.exe --uninstall`), then restart Live.

## For the person running Studio

```sh
studio connect-ableton 192.168.1.23   # Live's address or name; answers once Live is heard
studio find-ableton                   # the Lives with Studio Link on this network
```

`studio connect-ableton` is `studio do transport_link.connect_ableton
host=<address> [port]`; with no port it tries 9001 and 47201-47203. It tells Live where Studio is, follows Live
over OSC on port 9000, and makes Studio its remote. It reports success only
once Live's transport is heard. If Live isn't heard, the error says what came
back: nothing on Live's port (Live closed, or Studio Link not picked), or
Live answered but its transport doesn't get back (this computer's
firewall: allow UDP 9000). Live remembers the address, so after a Live
restart it sends to Studio again without another connect.
