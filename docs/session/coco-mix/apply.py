"""Put Signal's blocks in place of the Coco mix's plug-ins that aren't installed.

    python3 -I docs/session/coco-mix/apply.py [stand-ins.json] [--skip-absent] [--only Silencer,KClip3,…]

Talks to the engine at STUDIO_ENGINE (default http://127.0.0.1:7410) with
the Coco project open in it. `--only` takes the plug-ins (by `was`) to
replace, leaving the rest hosted (a machine with Valhalla). Finds every block first, by its track's name
and the plug-in in it, and changes nothing unless each is found exactly
once; then each is replaced, named and set, as a few labelled undo steps (a
batch holds at most 64 actions). An entry's `then` blocks (each a `kind`,
an `as` and its `params`) are added straight after it: a stand-in two
blocks long (KClip3's: a gain into a clip, the clip's output back down).
"""

import json
import os
import pathlib
import sys
import urllib.request

ENGINE = os.environ.get("STUDIO_ENGINE", "http://127.0.0.1:7410").rstrip("/")
BATCH = 64


def post(route, body):
    request = urllib.request.Request(ENGINE + route, json.dumps(body).encode(), {"content-type": "application/json"})
    try:
        with urllib.request.urlopen(request) as answer:
            return json.load(answer)
    except urllib.error.HTTPError as refused:
        sys.exit(f"{route} refused: {refused.read().decode(errors='replace')}")


def processor(block):
    """A block's processor as the engine names it: `vst3:<id>`, `fts:<name>`."""
    kind = block.get("kind", {})
    if "plugin" in kind:
        return f"{kind['plugin']['format']}:{kind['plugin']['id']}"
    return f"fts:{kind.get('signal', '')}"


def blocks(lanes):
    """Every block in `lanes`, with its lane's name, a module's own lanes too."""
    for lane in lanes:
        for block in lane.get("blocks", []):
            yield lane.get("name", "Main"), block
            yield from blocks(block.get("lanes", []))


def placed(lanes):
    """Every block in `lanes` with its lane's name and its place in that lane, a module's own lanes too."""
    for lane in lanes:
        for at, block in enumerate(lane.get("blocks", [])):
            yield lane.get("name", "Main"), at, block
            yield from placed(block.get("lanes", []))


def find(entry, names, chains):
    """The one block holding `entry`'s plug-in on the one track of its name, or why not."""
    places = []
    for chain in chains:
        track = chain["owner"].get("track") if isinstance(chain["owner"], dict) else None
        if track is None or names.get(track) != entry["name"]:
            continue
        places += [(track, lane, block["id"], at) for lane, at, block in placed(chain["chain"]["lanes"]) if processor(block) == entry["plugin"]]
    if len(places) != 1:
        return None, f"{entry['was']} on {entry['name']!r}: {len(places)} blocks hold {entry['plugin']}, not one"
    return places[0], None


def absent(why):
    return ": 0 blocks hold" in why


def actions_for(place, entry):
    track, lane, block, at = place
    where = {"owner": {"track": track}, "layer": lane, "block": block}
    yield {"action": "replace_block", **where, "kind": {"signal": entry["kind"]}, "name": entry["as"]}
    for parameter, value in entry["params"].items():
        yield {"action": "set_block_parameter", **where, "parameter": parameter, "value": value}
    for n, then in enumerate(entry.get("then", []), 1):
        added = str(int(block) * 1000 + n)  # a block number of its own, beside the one it follows
        yield {"action": "add_block", "owner": {"track": track}, "layer": lane, "at": at + n, "block": {"id": added, "kind": {"signal": then["kind"]}, "name": then["as"]}}
        for parameter, value in then["params"].items():
            yield {"action": "set_block_parameter", "owner": {"track": track}, "layer": lane, "block": added, "parameter": parameter, "value": value}


def main():
    arguments = sys.argv[1:]
    only = None
    if "--only" in arguments:
        at = arguments.index("--only")
        only = {name.strip() for name in arguments[at + 1].split(",")}
        del arguments[at : at + 2]
    skip_absent = "--skip-absent" in arguments
    arguments = [argument for argument in arguments if argument != "--skip-absent"]
    spec = json.loads(pathlib.Path(arguments[0] if arguments else pathlib.Path(__file__).with_name("stand-ins.json")).read_text())
    if only is not None:
        unknown = only - {entry["was"] for entry in spec["blocks"]}
        if unknown:
            sys.exit(f"--only names what the file doesn't: {sorted(unknown)}")
        spec["blocks"] = [entry for entry in spec["blocks"] if entry["was"] in only]
    project = post("/action", {"action": "get_project"})
    names = {track["id"]: track.get("name") for track in project["tracks"]}
    chains = post("/action", {"action": "list_chains"})["chains"]
    found = [(entry, *find(entry, names, chains)) for entry in spec["blocks"]]
    skipped = [why for _, _, why in found if why and skip_absent and absent(why)]
    wrong = [why for _, _, why in found if why and why not in skipped]
    if wrong:
        sys.exit("not the project this is for; nothing changed (an earlier version: --skip-absent):\n  " + "\n  ".join(wrong))
    for why in skipped:
        print(f"skipped, not in this version: {why}")
    steps = []
    for entry, place, _ in [found_one for found_one in found if found_one[1]]:
        group = list(actions_for(place, entry))
        if steps and len(steps[-1]) + len(group) > BATCH:
            steps.append([])
        if not steps:
            steps.append([])
        steps[-1].extend(group)
    for n, actions in enumerate(steps, 1):
        answer = post("/batch", {"actions": actions, "label": f"{spec['label']} ({n}/{len(steps)})"})
        print(f"step {n}/{len(steps)}: {len(actions)} actions, revision {answer.get('revision')}")
    print(f"{sum(1 for _, place, _ in found if place)} blocks replaced")


if __name__ == "__main__":
    main()
