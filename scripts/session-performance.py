#!/usr/bin/env python3
"""Measure scratch .session files with the release mix bench, null device only.

Pass the executable produced by cargo build --release -p studio-engine --bench mix.
The bench registers Studio's built-ins but does not start third-party plug-ins.
Pick a sounding section. First sound includes opening and seeking, and is polled
by the control thread during warm-up. Use --check to enforce one target.
"""
import argparse
import json
from pathlib import Path
import subprocess
import sys


def measure(args, song, block):
    command = [
        args.bench.resolve(), "--profile", "release", "--tracks", "200",
        "--session", song.resolve(), "--block", str(block), "--from", str(args.start),
        "--live", str(args.live), "--warm", "4", "--seconds", str(args.seconds), "--ahead", args.ahead,
    ]
    output = subprocess.check_output(command, text=True)
    if args.logs:
        args.logs.mkdir(exist_ok=True, parents=True)
        (args.logs / f"{song.stem}-{block}-{args.live}-{args.ahead}.log").write_text(output)
    report = json.loads(output.splitlines()[-1])
    if "debug assertions" in report["profile"]:
        raise ValueError("use the release bench")
    health = json.loads(next(line[7:] for line in output.splitlines() if line.startswith("audio: ")))
    return report, health


def passed(target, report):
    if target == "first-sound":
        return report["first_sound_ms"] is not None and report["first_sound_ms"] < 3000
    if target == "playback":
        return (
            report["first_sound_ms"] is not None
            and report["blocks"] > 0
            and report["worst_us"] < report["deadline_us"] / 2
            and report["incidents"] == 0
            and report["ahead_underruns"] == 0
            and report["playback_short"] == 0
        )
    return True


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bench", type=Path)
    parser.add_argument("songs", type=Path, nargs="+")
    parser.add_argument("--start", type=float, default=60)
    parser.add_argument("--seconds", type=float, default=10)
    parser.add_argument("--ahead", choices=["off", "on"], default="off")
    parser.add_argument("--live", type=int, default=0, help="monitor this many scratch audio tracks")
    parser.add_argument("--block", type=int, action="append")
    parser.add_argument("--logs", type=Path)
    parser.add_argument("--check", choices=["first-sound", "playback"])
    args = parser.parse_args()
    if args.live < 0:
        parser.error("expected a nonnegative number of inputs")
    if args.seconds <= 0 or args.start < 0:
        parser.error("expected a positive duration and nonnegative start")
    print("song   frames  open_ms  sound_ms  p50_us  p99_us p99.9_us  worst_us  incidents  missed  late  over  short  guard_short  guard_warm  cores")
    ok = True
    for song in args.songs:
        for block in args.block or ([128] if args.check else [64, 128, 256, 512]):
            r, h = measure(args, song, block)
            sound = "-" if r["first_sound_ms"] is None else f"{r['first_sound_ms']:.1f}"
            good = passed(args.check, r)
            ok &= good
            print(f"{song.stem} {block:6} {r['open_ms']:8.1f} {sound:>9} {r['p50_us']:7.0f} "
                  f"{r['p99_us']:7.0f} {r['p999_us']:8.0f} {r['worst_us']:9.1f} {r['incidents']:10} {r['missed']:7} "
                  f"{h['xruns']:5} {h['over_budget']:5} {r['playback_short']:6} {r['ahead_underruns']:12} "
                  f"{h['ahead_underruns'] - r['ahead_underruns']:11} {r['cpu_cores']:6.2f}",
                  "" if good else "FAIL", flush=True)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
