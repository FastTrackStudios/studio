#!/usr/bin/env python3
"""A library the size and shape of a real one, as files under <out>/Studio/ on
top of the made-up library (tests/web/open-large.sh writes that first):
35 songs, each with the bulk a real song folder has (Media, Backups/<dates>,
Peaks, Samples, Ignition), the setlists, ~22,000 folders of sample libraries
and Signal's rigs. About 23,000 folders: what stuck the three web apps on
"Opening…" (a real Studio/ is 23,458 folders, 2.45 million files; small files
stand in for the audio, only the number of tree entries matters here).

  scale-library.py <out>
"""
import os
import sys

out = os.path.join(sys.argv[1], "Studio")


def put(path, text="x\n"):
    path = os.path.join(out, path)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as file:
        file.write(text)


for n in range(4, 36):
    song = f"Songs/Song {n:02d}"
    put(f"{song}/Song {n:02d}.session", "session\n")
    for i in range(30):
        put(f"{song}/Media/track-{i:02d}.wav")
    for d in range(8):
        for i in range(6):
            put(f"{song}/Backups/2026-11-{10 + d:02d}/b-{i}.session")
    for i in range(12):
        put(f"{song}/Peaks/p-{i}.reapeaks")
    for a in "ab":
        for i in range(5):
            put(f"{song}/Samples/{a}/s-{i}.wav")
    for i in range(3):
        put(f"{song}/Ignition/show-{i}.ig")
for lib in range(215):
    for sub in range(100):
        put(f"Libraries/Library {lib:03d}/Samples/part-{sub:03d}/a.wav")
for rig in range(300):
    for i in range(5):
        put(f"Signal/rig-{rig:03d}/pack-{i}.signalpack")
