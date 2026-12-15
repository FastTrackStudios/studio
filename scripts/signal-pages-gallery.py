#!/usr/bin/env python3
"""Signal's pages gallery: every main page and look of Signal at desktop, iPad
and iPhone sizes, drawn by `signal shot` at Retina density, for the docs and the
landing pages.

    scripts/signal-pages-gallery.py [--only PAGE[,PAGE]] [--sizes WxH[,WxH]]

Run in the dev shell (`just signal-pages-gallery`). It builds Signal, makes the
frame faces when target/bundle has none, and draws each page into
docs/signal/pages/<page>-<WxH>.png, then docs/signal/pages/README.md (a table,
thumbnails linked).

What it draws is the demo, never anyone's own: a throwaway HOME whose Signal
home holds the factory library (installed by Signal itself) and the demo cue
sheet, and whose Studio home holds the demo set (apps/signal/demo). The rig is
drawn as playing (`--as-playing`: a shot plays nothing). The PNGs are
quantized (pngquant) and squeezed (oxipng), from the PATH or through
`nix shell` when they're not on it.
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "signal" / "pages"
DEMO = ROOT / "apps" / "signal" / "demo"
SIGNAL = ROOT / "target" / "debug" / "signal"
FACES = ROOT / "target" / "bundle" / "signal-frame"

# The faces gallery's sizes (docs/signal/faces), in the same order.
SIZES = [
    ("desktop", "1440x900"),
    ("desktop", "1920x1080"),
    ("iPad", "1194x834"),
    ("iPad", "1366x1024"),
    ("iPad upright", "834x1194"),
    ("iPhone", "844x390"),
    ("iPhone upright", "390x844"),
    ("iPhone 16 Pro upright", "402x874"),
]
SCALE = "2"

# (page, what it shows, clicks, view.json or None). The first is the lead shot.
PAGES = [
    ("perform", "Perform: the rig, the set in the sidebar, the progress bar, the switches", ["[data-foot=routing]"], None),
    ("fx-row", "The FX row on a block's face (the Post Comp)", ["[data-foot=build]", "[data-build-block=comp]", "[data-foot=perform]", "[data-foot=routing]"], None),
    ("browser", "The Browser", ["[data-foot=browser]"], None),
    ("arrangement", "The song's arrangement", ["[data-foot=arrangement]"], None),
    ("switches-normal", "The switches, Normal (full height)", ["[data-foot=routing]"], {"switches_collapsed": False}),
    ("profile", "The Profile sidebar", ["[data-side-tab=Profile]"], None),
    ("build", "Build: the stacks layer and the patch by module", ["[data-foot=build]"], None),
    ("view-menu", "The View menu", ["[data-view-menu]"], None),
    ("rigs", "The rig chooser", ["[data-foot=way-out]"], None),
]


def run(cmd, **kw):
    print("+", " ".join(str(c) for c in cmd), flush=True)
    return subprocess.run(cmd, check=True, **kw)


def build():
    run(["cargo", "build", "-p", "signal-app", "--bin", "signal"], cwd=ROOT)
    if not (FACES / "rig-faces" / "faces.json").is_file():
        gen = ROOT / "target" / "bundle" / "signal-frame-gen"
        run(["cargo", "run", "-q", "--release", "-p", "plugin-faces", "--", str(gen)], cwd=ROOT)
        FACES.mkdir(parents=True, exist_ok=True)
        shutil.rmtree(FACES / "rig-faces", ignore_errors=True)
        shutil.copytree(gen / "rig-faces", FACES / "rig-faces")


def demo_home(home: Path):
    """A HOME holding the demo: Signal's home with the cue sheet and where
    the set is, Studio's with the set."""
    studio = home / "Studio"
    shutil.copytree(DEMO / "Setlists", studio / "Setlists")
    (studio / "Songs").mkdir(parents=True)
    signal = home / "Library" / "Application Support" / "Signal" / "Studio"
    signal.mkdir(parents=True)
    shutil.copy(DEMO / "cues.json", signal / "cues.json")
    launch = {"setlist": "Sunday Morning", "setlists": str(studio / "Setlists"), "songs": str(studio / "Songs")}
    (signal / "launch.json").write_text(json.dumps(launch))
    return studio, signal


def shoot(env, signal_home: Path, page, size, out: Path) -> bool:
    name, _, clicks, prefs = page
    view = signal_home / "view.json"
    view.unlink(missing_ok=True)
    if prefs is not None:
        view.write_text(json.dumps(prefs))
    cmd = [str(SIGNAL), "shot", str(out), "--profile", "Worship", "--size", size, "--scale", SCALE, "--as-playing"]
    for click in clicks:
        cmd += ["--click", click]
    done = subprocess.run(cmd, env=env, capture_output=True, text=True, timeout=300)
    view.unlink(missing_ok=True)
    if done.returncode != 0:
        why = (done.stderr.strip().splitlines() or ["failed"])[-1]
        print(f"  {name} at {size}: {why}", flush=True)
        out.unlink(missing_ok=True)
        return False
    return True


def squeeze(files):
    tools = [shutil.which("pngquant"), shutil.which("oxipng")]
    quant = ["pngquant", "--quality", "70-90", "--speed", "1", "--force", "--ext", ".png", "--skip-if-larger"]
    oxi = ["oxipng", "-q", "-o", "3", "--strip", "safe"]
    names = [str(f) for f in files]
    if all(tools):
        subprocess.run(quant + names)
        subprocess.run(oxi + names, check=True)
    else:
        script = " ".join(quant) + ' "$@"; ' + " ".join(oxi) + ' "$@"'
        run(["nix", "shell", "nixpkgs#pngquant", "nixpkgs#oxipng", "-c", "sh", "-c", script, "squeeze"] + names)


def readme(made):
    lines = [
        "# Signal's pages",
        "",
        "Every main page and look of Signal at desktop, iPad and iPhone sizes, drawn at",
        "2× by `signal shot` with the demo set and the factory rig (`apps/signal/demo`).",
        "Made by `just signal-pages-gallery`; made again whenever a page changes. Each",
        "is `<page>-<WxH>.png`, the size in layout points (the picture is twice it).",
        "The blocks' faces are `docs/signal/faces/`.",
        "",
        "| Page | " + " | ".join(f"{kind} {size}" for kind, size in SIZES) + " |",
        "|---|" + "---|" * len(SIZES),
    ]
    for name, what, _, _ in PAGES:
        cells = []
        for _, size in SIZES:
            file = f"{name}-{size}.png"
            cells.append(f'[<img src="{file}" width="160" alt="{what}, {size}">]({file})' if file in made else "—")
        lines.append(f"| **{name}**<br>{what} | " + " | ".join(cells) + " |")
    total = sum((OUT / f).stat().st_size for f in made)
    lines += ["", f"{len(made)} pictures, {total / 1e6:.1f} MB. — : that page isn't on that size's screen (a phone has its own pages)."]
    (OUT / "README.md").write_text("\n".join(lines) + "\n")
    return total


def main(argv):
    only = sizes = None
    args = iter(argv)
    for arg in args:
        if arg == "--only":
            only = set(next(args).split(","))
        elif arg == "--sizes":
            sizes = set(next(args).split(","))
        else:
            sys.exit(__doc__)
    build()
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="signal-gallery-") as tmp:
        home = Path(tmp)
        studio, signal_home = demo_home(home)
        env = dict(os.environ, HOME=str(home), STUDIO_HOME=str(studio), SIGNAL_FRAME_DIR=str(FACES), OTEL_SDK_DISABLED="true")
        fresh = []
        for page in PAGES:
            if only and page[0] not in only:
                continue
            for _, size in SIZES:
                if sizes and size not in sizes:
                    continue
                out = OUT / f"{page[0]}-{size}.png"
                if shoot(env, signal_home, page, size, out):
                    fresh.append(out)
    if fresh:
        squeeze(fresh)
    made = sorted(p.name for p in OUT.glob("*.png"))
    total = readme(made)
    print(f"{len(made)} pictures, {total / 1e6:.1f} MB in {OUT.relative_to(ROOT)}")
    if total > 30e6:
        print("warning: past the 30 MB the gallery is kept under", file=sys.stderr)


if __name__ == "__main__":
    main(sys.argv[1:])
