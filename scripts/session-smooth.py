#!/usr/bin/env python3
"""Time a focused scratch Session in a private loft-dev desktop with null audio.

Run the window with RUST_LOG=warn,studio::frames=trace and stderr in LOG.
Start stopped, with the pointer coordinates over tracks. The default run
scrolls back to the starting row. For a particular song, --gestures takes a
JSON object mapping phase names to lists of loft-input script lines (use
only on disposable copies: these can edit and save). No idle gap is filtered.
"""
import argparse
import json
import math
import os
from pathlib import Path
import re
import socket
import subprocess
import sys


def control(folder, pid):
    path = folder / f"control-{pid}"
    client = socket.socket(socket.AF_UNIX)
    client.settimeout(20)
    client.connect(str(path.with_suffix(".sock")))
    stream = client.makefile("rw")
    secret = json.loads(path.with_suffix(".json").read_text())["pass"]
    print(json.dumps({"hello": {"pass": secret}}), file=stream, flush=True)
    json.loads(stream.readline())
    request = 0

    def run(action):
        nonlocal request
        request += 1
        print(json.dumps({"id": request, "run": {"action": action}}), file=stream, flush=True)
        while True:
            reply = json.loads(stream.readline())
            if reply.get("id") == request:
                if "ok" not in reply:
                    raise RuntimeError(reply)
                return reply["ok"]

    return run


def check(name, stamps):
    gaps = sorted(b - a for a, b in zip(stamps, stamps[1:]))
    if not gaps or gaps[0] < 0:
        print(name, "missing or invalid frame stream")
        return False
    p95 = gaps[math.ceil(len(gaps) * 0.95) - 1]
    peak = gaps[-1]
    paced = name in ("play", "scroll")
    ok = peak <= 100 and (not paced or (len(gaps) >= 60 and p95 <= 16.7))
    print(f"{name:16} {len(gaps):5} frames   p95 {p95:7.2f} ms   max {peak:8.2f} ms", "PASS" if ok else "FAIL")
    return ok


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("session", help="loft-dev session name")
    parser.add_argument("pid", type=int)
    parser.add_argument("log", type=Path)
    parser.add_argument("--gestures", type=Path)
    parser.add_argument("--input", default="loft-input")
    args = parser.parse_args()
    if not re.fullmatch(r"[a-zA-Z0-9_-]+", args.session):
        parser.error("expected a private loft-dev name")
    folder = Path(os.environ["XDG_RUNTIME_DIR"]) / f"loft-dev-{args.session}/run/fts-studio"
    run = control(folder, args.pid)
    phases = {
        "play": ["wait 3000"],
        "scroll": ["move 820 572"] + [f"scroll {d} 1\nwait 45" for d in (["down"] * 8 + ["up"] * 8) * 4],
        "zoom": ["keydown ctrl"] + [f"scroll {d} 1\nwait 90" for d in ["up"] * 4 + ["down"] * 4] + ["keyup ctrl", "wait 500"],
    }
    if args.gestures:
        phases.update(json.loads(args.gestures.read_text()))

    def drive(lines):
        subprocess.run([args.input, "-s", args.session, "script"], text=True,
                       input="\n".join(lines) + "\n", check=True, timeout=30)

    with args.log.open(errors="replace") as log:
        def frames():
            return [float(x) for x in re.findall(r"redraw +frame_ms=([0-9.]+)", re.sub(r"\x1b\[[0-9;]*m", "", log.read()))]

        run("transport.play")
        try:
            log.seek(0, 2)
            drive(["wait 1200"])
            previous = frames()
            if not previous:
                raise RuntimeError("no redraws, check studio::frames=trace and the focused window")
            run("read.get_audio_health")
            passed = True
            for name, lines in phases.items():
                drive(lines)
                # Ask the UI for a reply, so a stall outlasting the input
                # sequence counts even when it straddles the last gesture.
                health = run("read.get_audio_health")
                drive(["wait 150"])
                stamps = previous[-1:] + frames()
                passed &= check(name, stamps)
                previous = stamps
                for counter in ("xruns", "over_budget", "ahead_underruns"):
                    if health[counter]:
                        print(name, counter, health[counter])
                        passed = False
        finally:
            run("transport.stop")
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
