#!/usr/bin/env python3
"""Write `Studio Follow.amxd`: the Max for Live audio effect that sends
Ableton Live's transport to Studio as OSC (`midi-sync`'s `osc` module).

    python3 make-device.py [host] [port] [out]   (default 192.168.1.128 9000)

Every 5 ms of the scheduler's logical time (`clocker`) it polls `plugsync~` (the
host's transport, read on the audio thread) and sends

    /studio/follow <stamp ms mod 65536> <beats> <playing> <bpm> <num> <den>

to `udpsend`. Audio passes straight through (`plugin~` to `plugout~`).
The .amxd is a 32-byte header, then the patcher as JSON.
"""

import json
import struct
import sys

HOST = sys.argv[1] if len(sys.argv) > 1 else "192.168.1.128"
PORT = int(sys.argv[2]) if len(sys.argv) > 2 else 9000

boxes = []
lines = []


def box(ident, text, x, y, inlets, outlets, outlettype=None, maxclass="newobj", presentation=None, **extra):
    b = {
        "id": ident,
        "maxclass": maxclass,
        "numinlets": inlets,
        "numoutlets": outlets,
        "patching_rect": [x, y, max(40.0, 7.0 * len(text) + 12), 22.0],
    }
    if text:
        b["text"] = text
    if outlettype is not None:
        b["outlettype"] = outlettype
    if presentation:
        b["presentation"] = 1
        b["presentation_rect"] = presentation
    b.update(extra)
    boxes.append({"box": b})


def wire(src, outlet, dst, inlet):
    lines.append({"patchline": {"source": [src, outlet], "destination": [dst, inlet]}})


# Audio straight through.
box("in", "plugin~", 20, 20, 2, 2, ["signal", "signal"])
box("out", "plugout~", 20, 70, 2, 0)
wire("in", 0, "out", 0)
wire("in", 1, "out", 1)

# Start: on load, the poll started. `clocker` says the scheduler's logical
# time since then, the time `plugsync~` answers in: in Live the scheduler
# runs in the audio thread, a buffer's events all at once, each at its own
# logical time, so a wall clock (`cpuclock`) would be up to a poll off.
box("load", "live.thisdevice", 200, 20, 1, 3, ["bang", "int", "int"])
box("start", "t 1", 200, 50, 1, 1, ["int"])
wire("load", 0, "start", 0)
box("clock", "clocker 5", 200, 110, 2, 1, ["float"])
wire("start", 0, "clock", 0)

# Each poll: the transport first (right), then the stamp (left, hot).
box("poll", "t f b", 200, 140, 1, 2, ["float", "bang"])
wire("clock", 0, "poll", 0)
box("sync", "plugsync~", 360, 180, 1, 9, ["int", "int", "int", "float", "list", "float", "float", "int", "int"])
wire("poll", 1, "sync", 0)
box("signature", "unpack i i", 470, 220, 1, 2, ["int", "int"])
wire("sync", 4, "signature", 0)

box("stamp", "expr fmod($f1\\, 65536.)", 200, 320, 1, 1, [""])
wire("poll", 0, "stamp", 0)

box("message", "pack 0. 0. 0 0. 4 4", 200, 360, 6, 1, [""])
wire("stamp", 0, "message", 0)
wire("sync", 6, "message", 1)
wire("sync", 0, "message", 2)
wire("sync", 5, "message", 3)
wire("signature", 0, "message", 4)
wire("signature", 1, "message", 5)
box("address", "prepend /studio/follow", 200, 400, 1, 1, [""])
wire("message", 0, "address", 0)
box("send", f"udpsend {HOST} {PORT}", 200, 440, 1, 0)
wire("address", 0, "send", 0)

# On the device: where it sends, the place it says, and two other hosts.
box("title", f"Studio Follow → {HOST}:{PORT}", 20, 480, 1, 0, maxclass="comment", presentation=[4.0, 2.0, 170.0, 18.0])
box("beats", "", 360, 300, 1, 2, ["", "bang"], maxclass="flonum", presentation=[4.0, 24.0, 90.0, 20.0], format=6, parameter_enable=0)
wire("sync", 6, "beats", 0)
box("playing", "", 470, 300, 1, 1, ["int"], maxclass="toggle", presentation=[100.0, 24.0, 20.0, 20.0], parameter_enable=0)
wire("sync", 0, "playing", 0)
box("to_studio", f"host {HOST}", 20, 520, 2, 1, [""], maxclass="message", presentation=[4.0, 50.0, 120.0, 20.0])
box("to_here", "host 127.0.0.1", 20, 550, 2, 1, [""], maxclass="message", presentation=[4.0, 74.0, 120.0, 20.0])
wire("to_studio", 0, "send", 0)
wire("to_here", 0, "send", 0)

patcher = {
    "patcher": {
        "fileversion": 1,
        "appversion": {"major": 8, "minor": 1, "revision": 2, "architecture": "x64", "modernui": 1},
        "classnamespace": "box",
        "rect": [100.0, 100.0, 700.0, 620.0],
        "openrect": [0.0, 0.0, 180.0, 169.0],
        "bglocked": 0,
        "openinpresentation": 1,
        "default_fontsize": 10.0,
        "default_fontface": 0,
        "default_fontname": "Arial Bold",
        "gridonopen": 1,
        "gridsize": [8.0, 8.0],
        "gridsnaponopen": 1,
        "objectsnaponopen": 1,
        "statusbarvisible": 2,
        "toolbarvisible": 1,
        "boxanimatetime": 500,
        "enablehscroll": 1,
        "enablevscroll": 1,
        "devicewidth": 180.0,
        "description": "Sends Live's transport to Studio as OSC",
        "digest": "",
        "tags": "",
        "style": "",
        "subpatcher_template": "",
        "boxes": boxes,
        "lines": lines,
        "dependency_cache": [],
        "latency": 0,
        "project": {
            "version": 1,
            "creationdate": 3590052493,
            "modificationdate": 3590052493,
            "viewrect": [0.0, 0.0, 300.0, 500.0],
            "autoorganize": 1,
            "hideprojectwindow": 1,
            "showdependencies": 1,
            "autolocalize": 0,
            "contents": {"patchers": {}},
            "layout": {},
            "searchpath": {},
            "detailsvisible": 0,
            "amxdtype": 1633771873,
            "readonly": 0,
            "devpathtype": 0,
            "devpath": ".",
            "sortmode": 0,
            "viewmode": 0,
        },
        "autosave": 0,
    }
}

text = json.dumps(patcher, indent="\t", ensure_ascii=False).encode() + b"\n\0"
header = b"ampf" + struct.pack("<I", 4) + b"aaaa" + b"meta" + struct.pack("<I", 4) + b"\0\0\0\0"
out = sys.argv[3] if len(sys.argv) > 3 else "Studio Follow.amxd"
with open(out, "wb") as f:
    f.write(header + b"ptch" + struct.pack("<I", len(text)) + text)
print(f"wrote {out}: {HOST}:{PORT}")
