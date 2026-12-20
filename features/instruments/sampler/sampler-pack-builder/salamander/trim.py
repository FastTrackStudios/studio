#!/usr/bin/env python3
"""The Salamander Grand Piano V3 (Alexander Holm, CC-BY 3.0) trimmed to what
Keyflow ships: its 30 recorded keys (minor thirds from A0) at five of its 16
velocity layers, the layers' velocity ranges widened to meet, no release or
pedal noise samples, each sample cut to its first six seconds with a
half-second fade (a chart's chords rarely ring longer; whole, the samples
decode to almost a gigabyte).

    trim.py <SalamanderGrandPianoV3.sfz> <out folder>

writes `<out folder>/salamander-keyflow.sfz` and the cut samples beside it.
Then

    cargo run --release -p sampler-bank --example sfz_to_signalpack -- \\
        <out folder>/salamander-keyflow.sfz <out folder> "Salamander Grand.signalpack" \\
        --ogg 0.5 --name "Salamander Grand Piano" --vendor "Alexander Holm (CC-BY 3.0)"

writes the pack. Python's standard library only.
"""
import array
import os
import re
import sys
import wave

# The layers kept, and the velocities each now answers (1..127, no gaps).
LAYERS = {3: (1, 44), 7: (45, 60), 10: (61, 80), 13: (81, 100), 16: (101, 127)}
SECONDS = 6.0
FADE = 0.5

REGION = re.compile(r"<region>\s+sample=(?P<sample>\S+)\s+(?P<rest>.*)")
LAYER = re.compile(r"v(\d+)\.wav$")


def cut(source, target):
    """`source` (16-bit PCM WAV) cut to SECONDS, its last FADE faded out."""
    with wave.open(source, "rb") as wav:
        params = wav.getparams()
        if params.sampwidth != 2:
            raise SystemExit(f"{source}: 16-bit samples only")
        frames = min(params.nframes, int(params.framerate * SECONDS))
        data = array.array("h", wav.readframes(frames))
    channels = params.nchannels
    fade = int(params.framerate * FADE)
    for frame in range(max(0, frames - fade), frames):
        gain = (frames - frame) / fade
        for channel in range(channels):
            at = frame * channels + channel
            data[at] = int(data[at] * gain)
    os.makedirs(os.path.dirname(target), exist_ok=True)
    with wave.open(target, "wb") as out:
        out.setparams(params._replace(nframes=frames))
        out.writeframes(data.tobytes())


def main(sfz, out_folder):
    root = os.path.dirname(os.path.abspath(sfz))
    lines = ["// Salamander Grand Piano V3 by Alexander Holm, CC-BY 3.0", "// trimmed for Keyflow: 30 keys x 5 velocity layers, 6 s", "<group>"]
    for line in open(sfz, encoding="utf-8", errors="replace"):
        match = REGION.match(line.strip())
        if not match:
            continue
        sample = match["sample"].replace("\\", "/")
        layer = LAYER.search(sample)
        # Only the notes (release and pedal samples are named otherwise).
        if not layer or int(layer[1]) not in LAYERS or "harm" in sample or "rel" in sample or "pedal" in sample:
            continue
        low, high = LAYERS[int(layer[1])]
        cut(os.path.join(root, sample), os.path.join(out_folder, sample))
        rest = re.sub(r"\b(lovel|hivel)=\d+\s*", "", match["rest"]).strip()
        lines.append(f"<region> sample={sample} {rest} lovel={low} hivel={high}")
    with open(os.path.join(out_folder, "salamander-keyflow.sfz"), "w", encoding="utf-8") as out:
        out.write("\n".join(lines) + "\n")
    print(f"{len(lines) - 3} regions")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
