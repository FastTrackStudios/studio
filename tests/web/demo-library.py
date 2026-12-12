#!/usr/bin/env python3
"""The public demo's library: a small copy of a recital, made for Drive (docs/apps.md,
"The public demo").

    tests/web/demo-library.py SOURCE VAULT OUT

SOURCE   a folder with Setlists/ and Songs/<title>/<title>.{song,session}
VAULT    a folder of song folders (<slug>/Media/Proxies/Reference.ogg), as Studio keeps them;
         several, joined with ":", are tried in order (the first holding a song's proxy wins)
OUT      the folder to make (Setlists/ and Songs/), which `drive put` takes into a space

Everything is READ ONLY from SOURCE and VAULT: files are copied, never written there.
What the copy holds is small on purpose (sessions, setlists, one reference proxy and one light show per song,
a few MB each, and its light show): the multitracks are not copied, so the demo's guests cannot be given them.
Each session's *reference* track (the one named "... REFERENCE ...") is pointed at the song's
own `Media/Proxies/Reference.ogg`, the compressed reference Studio makes. Every other audio item
names a file this copy does not hold (the stems stay where they are); it is kept, so the session
is the song as it was, but named from the song's Media folder instead of the path it had on the
computer it was made on.
"""
import json
import os
import re
import shutil
import sys

ALIASES = {"seven-nation-army": "7-nation-army", "dtla-cinematic-intro": "cinematic-intro"}
PROXY = "Media/Proxies/Reference.ogg"


def slug(title):
    base = re.sub(r"\s*\(.*?\)\s*$", "", title)
    base = base.replace("'", "").replace("’", "")
    base = re.sub(r"[^a-z0-9]+", "-", base.lower()).strip("-")
    return ALIASES.get(base, base)


def source_of(line):
    found = re.search(r'source "((?:[^"\\]|\\.)*)"', line)
    return found.group(1) if found else None


def repoint(text, proxy_held):
    """The session text with its reference clips on the proxy and the unreachable audio dropped."""
    lines = text.split("\n")
    reference = set()
    for line in lines:
        track = re.match(r'\s*\{id (\d+), name "?[^,]*REFERENCE', line)
        if track:
            reference.add(track.group(1))
    out, kept, dropped = [], 0, 0
    for line in lines:
        item = re.match(r"\s*\{id \d+, track (\d+), kind audio,", line)
        source = source_of(line) if item else None
        if item and source is not None:
            if item.group(1) in reference and proxy_held:
                line = line.replace(f'source "{source}"', f'source "{PROXY}"')
                kept += 1
            else:
                # Not held here: the item stays (a session without its audio items does not
                # open in the mixer), named from the song's Media folder, no longer by the
                # path it had on the computer it was made on.
                line = line.replace(f'source "{source}"', f'source "Media/{source.rsplit("/", 1)[-1]}"')
                dropped += 1
        out.append(line)
    return "\n".join(out), kept, dropped


def main(source, vault, out):
    if os.path.exists(out):
        sys.exit(f"{out} exists: remove it first")
    shutil.copytree(os.path.join(source, "Setlists"), os.path.join(out, "Setlists"))
    report = []
    for title in sorted(os.listdir(os.path.join(source, "Songs"))):
        folder = os.path.join(source, "Songs", title)
        if not os.path.isdir(folder):
            continue
        made = os.path.join(out, "Songs", title)
        os.makedirs(made)
        proxy = next((p for v in vault.split(":") if os.path.isfile(p := os.path.join(v, slug(title), PROXY))), None)
        held = proxy is not None
        if held:
            os.makedirs(os.path.join(made, "Media", "Proxies"))
            shutil.copyfile(proxy, os.path.join(made, PROXY))
        # The song's light show (Ignition/Recital 2026.ignition), small, from the first folder holding it.
        show_name = None
        for v in vault.split(":"):
            shows = os.path.join(v, slug(title), "Ignition")
            if os.path.isdir(shows):
                for show in sorted(os.listdir(shows)):
                    if show.endswith(".ignition"):
                        os.makedirs(os.path.join(made, "Ignition"), exist_ok=True)
                        shutil.copyfile(os.path.join(shows, show), os.path.join(made, "Ignition", show))
                        show_name = show_name or show[: -len(".ignition")]
                break
        for name in os.listdir(folder):
            path = os.path.join(folder, name)
            if name.endswith(".song"):
                shutil.copyfile(path, os.path.join(made, name))
            elif name.endswith(".session"):
                with open(path, encoding="utf-8") as f:
                    text, kept, dropped = repoint(f.read(), held)
                if show_name and "\nlight-show " not in text:
                    # The session names its show (its `light-show` line), as Studio writes it.
                    text = text.replace("\nversion 1\n", f'\nversion 1\nlight-show "{show_name}"\n', 1)
                with open(os.path.join(made, name), "w", encoding="utf-8") as f:
                    f.write(text)
                report.append({"song": title, "reference_clips": kept, "stems_renamed": dropped, "proxy": held})
            elif name.endswith(".analysis.json"):
                shutil.copyfile(path, os.path.join(made, name))
    print(json.dumps(report, indent=1))
    total = sum(os.path.getsize(os.path.join(d, f)) for d, _, fs in os.walk(out) for f in fs)
    print(f"{total / 1e6:.1f} MB in {out}")


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    main(*sys.argv[1:])
