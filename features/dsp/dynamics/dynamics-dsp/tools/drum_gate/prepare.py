"""Prepare this mix's six isolated gate inputs and VST3 component chunks.

Run in a separate scratch folder with input.RPP and a copy of Audio Files.
This deliberately handles only the mono, unit-rate, unity-gain items and
two fade shapes in the measured revision. Fails on different source layouts.
"""

import base64
import re
import struct
import wave
from pathlib import Path

import numpy as np

tracks = Path("input.RPP").read_text().split("\n  <TRACK ")[1:]
ids = [6, 7, 14, 15, 30, 35]


def component(i):
    tr = tracks[i].split("\n  >")[0]
    data = (
        re.search(r"Silencer\.vst3.*?\n(.*?)\n      >", tr, re.DOTALL).group(1).split()
    )
    b = b"".join(map(base64.b64decode, data))

    def u32(index):
        return struct.unpack_from("<I", b, index)[0]

    # Same variable-width pin map as rpp/src/plugin_state.rs.
    outputs = 12 + 8 * u32(8)
    size = outputs + 4 + 8 * u32(outputs)
    start = size + 12
    length = u32(start)
    if length + 16 != u32(size) or u32(start + 8 + length) != 0:
        raise ValueError("Expected a VST3 component and an empty controller")
    return b[start + 8 : start + 8 + length]


def render(i, start, end, root):
    t = tracks[i].split("\n  >")[0]
    result = np.zeros(end - start, "f")
    files = set(re.findall('FILE "(.*)"', t))
    if len(files) != 1:
        raise ValueError("Expected one source per microphone")
    with wave.open(str(Path(root) / files.pop())) as w:
        assert (w.getframerate(), w.getnchannels(), w.getsampwidth()) == (48000, 1, 2)
        for item in t.split("<ITEM")[1:]:
            info = {l.split()[0]: l.split()[1:] for l in item.splitlines() if l.strip()}
            if info["MUTE"][0] == "1":
                continue
            if info["PLAYRATE"][0] != "1" or info["VOLPAN"][:2] != ["1", "0"]:
                raise ValueError("Unexpected rate or gain")
            pos = float(info["POSITION"][0])
            a = round(pos * 48000)
            b = round((pos + float(info["LENGTH"][0])) * 48000)
            l = max(a, start)
            r = min(b, end)
            if r <= l:
                continue
            w.setpos(round((float(info["SOFFS"][0]) - pos) * 48000) + l)
            s = np.frombuffer(w.readframes(r - l), "<i2").astype("f") / 32768
            remaining = b - a
            for f in ["FADEOUT", "FADEIN"]:
                shape, manual, auto = info[f][:3]
                n = min(remaining, round((float(auto) or float(manual)) * 48000))
                remaining -= n
                if shape not in ["1", "1.1"]:
                    raise ValueError("Unexpected fade")
                if not n:
                    continue
                if f == "FADEIN":
                    idx = slice(0, max(0, a + n - l))
                    u = np.arange(l - a, min(r - a, n)) / n
                else:
                    idx = slice(max(0, b - n - l), None)
                    u = np.arange(min(b - l, n), b - r, -1) / n
                h = np.pi / 2
                s[idx] *= (
                    u * (2 - u)
                    if shape == "1"
                    else u
                    * (h + u * ((4 - 2.5 * h) + u * ((2 * h - 4) + u * (1 - h / 2))))
                )
            result[l - start : r - start] += s
    return result


def inputs(i, start, end, root):
    x = render(i, start - 61, end, root)
    # Kick In has JS time_adjustment before the gate. Its pre-FX send
    # to Kick Out is taken before the 61-sample delay and -120 dB dry mix.
    if i == 6:
        return x[:-61] + x[61:] * 2**-20, x[61:]
    return x[61:], render(i - 1, start, end, root) if i in (7, 15) else x[61:]


def synth():
    t = np.arange(48000 * 6) / 48000
    rng = np.random.default_rng(52)
    x = 0.001 * np.sin(2 * np.pi * 97 * t) + 0.002 * np.sin(2 * np.pi * 8200 * t)
    for at, amp, f, tau in [
        (0.3, 0.7, 180, 0.04),
        (1.1, 0.015, 180, 0.04),
        (1.9, 0.35, 180, 0.025),
        (1.925, 0.45, 180, 0.035),
        (2.65, 0.15, 9000, 0.18),
        (3.5, 0.55, 142, 0.22),
        (4.7, 0.035, 220, 1),
    ]:
        u = t[t >= at] - at
        x[t >= at] += (
            amp
            * np.exp(-u / tau)
            * (
                np.sin(2 * np.pi * f * u)
                + 0.3 * rng.standard_normal(len(u)) * np.exp(-u / 0.002)
            )
        )
    return x.astype("f")


if __name__ == "__main__":
    synth().tofile("probe.raw")
    for i in ids:
        Path(f"{i}.component").write_bytes(component(i))
        x, k = inputs(i, 0, 961 * 48000, ".")
        x.tofile(f"{i}.raw")
        if i in [7, 15]:
            k.tofile(f"{i}.key")
