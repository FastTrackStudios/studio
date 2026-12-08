# Let Studio follow your Ableton Live

Studio (on another computer) follows your Live set: it plays, stops and
seeks along with you, and can start and stop Live for you. You install one
small thing, once. You don't need Python, a terminal or any other software:
Live brings everything the script needs.

You need Ableton Live 11 or later, and both computers on the same network
(the same Wi-Fi, or a cable).

## 1. Download

Use the file you were sent for your computer:

- **Mac:** `studio-connect-ableton-macos.zip` (works on Apple silicon and Intel Macs)
- **Windows:** `studio-connect-ableton-windows.zip`

Unzip it (double-click it).

## 2. Run it

**Mac:** double-click `studio-connect-ableton`. It isn't signed yet, so the
first time macOS says it "can't be opened" or "cannot verify the developer":

1. Click **Done** (or **Cancel**).
2. Open **System Settings > Privacy & Security**, scroll down, and next to
   *"studio-connect-ableton" was blocked* click **Open Anyway**, then
   **Open Anyway** again and enter your password.
   (On older macOS: right-click the file, choose **Open**, then **Open**.)

**Windows:** double-click `studio-connect-ableton.exe`. If a blue
*"Windows protected your PC"* box appears, click **More info**, then
**Run anyway**.

A window opens, says where it installed Studio Link, and ends with
*Press Enter to close*. If you had installed it before, the old copy is kept
in `User Library/Studio Link backups`.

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
if something else has it, the first free of 47201-47203; Live's Log.txt says
which) and sends to Studio's port 9000.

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
