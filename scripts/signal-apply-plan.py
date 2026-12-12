#!/usr/bin/env python3
"""Apply a Signal plan: a JSON list of `{name, args}` signal_live actions,
run in order against the running Signal through `signal do`.

    python3 scripts/signal-apply-plan.py apps/signal/plans/recital-2026-12-12.json [--signal PATH] [--dry-run]

Stops at the first refusal. A `choose_rig` waits until that profile plays.
Back up Signal's home first (its profiles and cues.json): the plan replaces
each song's cues whole.
"""
import argparse, json, subprocess, sys, time

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("plan")
    parser.add_argument("--signal", default="signal")
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args()
    plan = json.load(open(args.plan))

    def do(name, arguments):
        done = subprocess.run([args.signal, "do", name, "--json", json.dumps(arguments)], capture_output=True, text=True)
        if done.returncode != 0:
            why = (done.stderr.strip().splitlines() or ["refused"])[-1]
            sys.exit(f"refused: {name} {json.dumps(arguments)[:200]}: {why}")
        out = done.stdout.strip()
        return json.loads(out) if out.startswith("{") else out

    for step in plan:
        name, arguments = step["name"], step["args"]
        label = arguments.get("song") or arguments.get("patch") or arguments.get("profile") or ""
        if args.dry_run:
            print("would", name, label)
            continue
        do(name, arguments)
        print("ok", name, label)
        if name.endswith("choose_rig"):
            for _ in range(120):
                state = do("signal_live.get_state", {})
                if state.get("rig", {}).get("rig") == "playing" and state.get("profile") == arguments["profile"]:
                    break
                time.sleep(0.5)
            else:
                sys.exit(f"{arguments['profile']} never loaded")
    if not args.dry_run:
        for song in {step["args"]["song"] for step in plan if step["name"].endswith("set_song_cues")}:
            changes = do("signal_live.get_changes", {"song": song}).get("changes") or []
            print(f"## {song}: " + ("; ".join(f"{c['section']} bar {c['bar']} -> {c['patch']}" for c in changes) or "no changes: holds"))

if __name__ == "__main__":
    main()
