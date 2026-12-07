# Studio Follow: Ableton Live's transport to Studio

`Studio Follow.amxd` is a Max for Live audio effect. On Live's master track it
sends Live's transport to Studio over the network as OSC, so Studio follows the
set: which song, the exact position, play and stop, seeks, tempo and time
signature. No AbleSet, no MIDI: Live's MIDI song position stops at beat 4,096,
and this set runs to 10,317.

## Install (once per set)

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
