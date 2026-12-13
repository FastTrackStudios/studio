# Studio Link and Studio Follow: Ableton Live's transport to Studio

Two ways to send Live's transport to Studio (and take Studio's commands),
on the same wire, so Studio can't tell them apart:

- **Studio Link** (`Studio_Link/`, shown in Live as "Studio Link"), a Control Surface: installed once on
  the Ableton computer, picked once in a Control Surface slot, it works in
  every set without being added to one. The always-on base.
- **Studio Follow** (`Studio Follow.amxd`), a Max for Live device on a set's
  Main track: reads the transport on the audio thread, so its place is the
  most exact. The precision add-on.

Only one is Studio's source at a time: with Studio Follow on the Main
track, Studio Link sends nothing; without it, Studio Link sends (it looks
every second). Commands are done by whichever holds the command port
(9001); both do them alike. If something else holds 9001, Studio Link takes
the first free of 47201, 47202, 47203 (`config.py` `COMMANDS`, the same list
as `transport_link::COMMAND_PORTS`), logs which and shows it in Live's status bar (`ports.py`, tested in `tests.py`).

Measured on voyager (Live 12.4.16, 48 kHz, one recording of both, Studio's
follower run on each against the device):

| | messages while playing | Studio following it, minus the device |
|---|---|---|
| Studio Follow (device) | 200 a second, in audio-buffer bursts | 0.04 ms median, 0.5 ms worst (`tests/follow.rs`) |
| Studio Link (script) | about 30 a second (gaps median 12 ms, worst 45 ms) | −10.6 ms mean, −14.1 … −2.2 (p5 … p95), 21.5 ms worst |

The script's place is about one audio buffer (512 frames) behind the
device's: `current_song_time` is read on Live's main thread. Within the
23 ms goal, without being in a set; the device is the precision add-on.

## Install Studio Link (once)

On the Ableton computer, run **`studio-connect-ableton`**, one download with
no Python, shell or terminal needed (`apps/studio-connect-ableton`; built by
`just studio-connect-ableton-mac` on a Mac, `just
studio-connect-ableton-windows` on Windows, or CI's `studio-connect-ableton`
workflow for both). It puts `Studio_Link/` into every Live 11+ User Library
it finds and keeps an earlier install in `Studio Link backups`. A friend's
one-page setup is [FRIEND-SETUP.md](FRIEND-SETUP.md).

Then restart Live, and in **Settings → Link, Tempo & MIDI**, pick
**Studio Link** in a free **Control Surface** slot, Input and Output
**None**.

## Connect from Studio, by Live's address

No address is baked in: Studio Link sends nowhere until a Studio says hello.

```sh
studio connect-ableton <Live's IP or name> [port]   # = studio do transport_link.connect_ableton host=… [port]
studio find-ableton                                 # = studio do transport_link.find_ableton
```

`connect_ableton` sends `/studio/hello <studio's address> 9000` to Live's
9001, 47201, 47202 and 47203 (just `port` when given) and controls Live on
the one that answers, using Studio's own address on the interface that reaches Live. It
follows Live over OSC on 9000 and controls it, and answers only once Live's
transport is heard (role remote, locked). Otherwise it is refused with what
came back, and the link is left as it was. Studio Link keeps the address in
`settings.json` beside the script, so a Live restart keeps sending there.
It answers a `/studio/ping` broadcast (and each hello) with `/studio/pong
<name> <Live version> <sends to> <its command port>`, which `find_ableton`
lists; `find_ableton` pings every command port on 255.255.255.255 and on
each local network's broadcast, not only the default route's. Live's log
(`Log.txt`) says `Studio Link: to …` when it starts and on each new hello.

`Studio Follow.amxd` is a Max for Live audio effect. On Live's master track it
sends Live's transport to Studio over the network as OSC, so Studio follows the
set: which song, the exact position, play and stop, seeks, tempo and time
signature. No AbleSet, no MIDI: Live's MIDI song position stops at beat 4,096,
and this set runs to 10,317.

## Install Studio Follow (once per set)

1. Copy `Studio Follow.amxd` to the Mac (any folder; the User Library's
   `Presets/Audio Effects/Max Audio Effect` keeps it in Live's browser).
2. Open the set, click the **Main** (master) track, and drag the device onto
   it (or double-click it in Live's browser with Main selected).
3. Its readout shows the song position in beats; the toggle is play. It
   passes audio straight through.
4. Save the set (the owner's call).

It sends to `192.168.1.128:9000` (battleship). The two buttons on the device
switch it to battleship or to this Mac (`127.0.0.1`) until the set is opened
again. Another address or port: `python3 make-device.py <host> <port>`.

## Studio's side

Studio follows it once told to listen on the port, and given the set's
follow table (`studio follow-table <set.als> <setlist id>`):

```json
{"action": "transport_link.follow_clock", "source": {"kind": "osc", "port": 9000}}
```

### Heard together

The stamps are the buffer Live's audio thread works on, so Live's output
latency isn't in them. Studio lines up what's heard from both: its own
output latency (the device's, and the plug-in latency its graph
compensates) it knows; Live's is given once, in ms (Live's Preferences →
Audio → Overall Latency, output side), and saved in the setlist's follow
table:

```json
{"action": "transport_link.set_follow_offset", "ms": 11.6}
```

## Studio as its remote

Studio can control Live as well as follow it (the mode selector's Remote
Ableton, or `transport_link.control_remote`):

```json
{"action": "transport_link.control_remote", "remote": {"host": "192.168.1.9", "port": 9001}}
```

The device takes `/studio/command play | stop | seek <beats> | play_at
<beats>` on UDP 9001 and moves Live through the Live API as AbleSet does:
a seek sets `start_time` (the start marker) then `current_song_time`;
`play_at` seeks so, then `start_playing`. A seek while playing jumps at
once (not quantized). Studio's own playhead moves only when Live is heard
there, so nothing echoes.

Max's `udpreceive` can't see who sent a command: the port listens on every
interface of the Mac. On the show's cable network that's battleship; on
the house Wi-Fi anyone could. If that matters, the Mac's firewall (System
Settings → Network → Firewall, on, then Live allowed) and the router keep
it; with the firewall off (as on voyager now) nothing asks to be clicked,
and with it on, macOS asks once to let **Live** accept incoming
connections: click **Allow**.

## What it sends

`/studio/follow <stamp> <beats> <playing> <bpm> <num> <den>`: the stamp is
Max's scheduler time in ms modulo 65,536 (`clocker`), the time `plugsync~`
answers in, polled every 5 ms of it. In Live the scheduler runs in the audio
thread a buffer at a time, so the messages arrive in bursts (2 or 3 every
11.6 ms at 512 samples, 44.1 kHz), each stamped with its own logical time;
Studio maps the stamps onto its own clock by the least delay over 2 s
(`midi-sync`'s `osc` module).

## The network

Studio's machine must be reached over the cable. On a Mac with both Wi-Fi and
a wired adapter on the same subnet, macOS sends through whichever service is
first in System Settings → Network → Set Service Order: put the wired adapter
above Wi-Fi, and check with `route -n get 192.168.1.128` (its `interface`).
