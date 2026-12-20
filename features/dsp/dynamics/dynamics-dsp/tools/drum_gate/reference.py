"""Probe Silencer 1.1.4 on arm64 macOS in memory, without an audio device.

Run after prepare.py in a scratch directory. Only this installed VST3 and
this stereo main + stereo key arrangement are supported. Uses the public
VST3 factory, component, IBStream and audio processor interfaces. Method
indices include the three inherited FUnknown methods. This is a measurement
tool, never loaded by Studio.
"""

import ctypes as c
import struct
import time
from pathlib import Path

import numpy as np

P, I, L = c.c_void_p, c.c_int, c.c_int64


def check(result):
    if result:
        raise RuntimeError(f"VST3 error {result}")


def call(obj, n, *args, ret=I):
    addr = c.cast(obj, c.POINTER(c.POINTER(P)))[0][n]
    return c.CFUNCTYPE(ret, P, *[I if isinstance(a, int) else P for a in args])(addr)(
        obj, *args
    )


def cf(name, types, args):
    fn = getattr(framework, name)
    fn.argtypes = types
    fn.restype = P
    return fn(*args)


framework = c.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
path = b"/Library/Audio/Plug-Ins/VST3/Silencer.vst3"
url = cf(
    "CFURLCreateFromFileSystemRepresentation", [P, P, L, I], [None, path, len(path), 1]
)
bundle = cf("CFBundleCreate", [P, P], [None, url])
dll = c.CDLL(path + b"/Contents/MacOS/Silencer")
dll.bundleEntry(P(bundle))
dll.GetPluginFactory.restype = P
factory = P(dll.GetPluginFactory())
uid = bytes.fromhex


def load(b):
    # IPluginFactory::createInstance, initialize, then query IAudioProcessor.
    obj = P()
    check(
        call(
            factory,
            6,
            uid("ABCDEF019182FAEB424C5341536C6E63"),
            uid("E831FF31F2D54301928EBBEE25697802"),
            c.byref(obj),
        )
    )
    check(call(obj, 3, None))
    proc = P()
    check(call(obj, 0, uid("42043F99B7DA453CA569E79D9AAEC33D"), c.byref(proc)))
    # Read-only IBStream vtable, alive through the synchronous setState call.
    pos = 0

    def read(_, dst, n, count):
        nonlocal pos
        x = b[pos : pos + n]
        c.memmove(dst, x, len(x))
        pos += len(x)
        if count:
            count[0] = len(x)
        return 0 if x else 1

    def seek(_, offset, mode, res):
        nonlocal pos
        pos = [0, pos, len(b)][mode] + offset
        if res:
            res[0] = pos
        return 0

    callbacks = [
        c.CFUNCTYPE(I, P, P, P)(lambda *_: -1),
        c.CFUNCTYPE(I, P)(lambda _: 2),
        c.CFUNCTYPE(I, P)(lambda _: 1),
        c.CFUNCTYPE(I, P, P, I, c.POINTER(I))(read),
        c.CFUNCTYPE(I, P, P, I, P)(lambda *_: 1),
        c.CFUNCTYPE(I, P, L, I, c.POINTER(L))(seek),
        c.CFUNCTYPE(I, P, c.POINTER(L))(lambda _, res: seek(_, 0, 1, res)),
    ]
    table = (P * 7)(*[c.cast(f, P) for f in callbacks])
    stream = c.cast(table, P)
    check(call(obj, 12, c.byref(stream)))
    if pos != len(b) or call(obj, 7, 0, 0) != 2:
        raise RuntimeError("State or key bus missing")
    arr = (L * 2)(3, 3)
    check(call(proc, 3, arr, 2, arr, 1))
    for direction, index in [(0, 0), (0, 1), (1, 0)]:
        check(call(obj, 10, 0, direction, index, 1))
    setup = c.create_string_buffer(struct.pack("@iiid", 0, 0, 1024, 48000.0))
    check(call(proc, 7, setup))
    check(call(obj, 11, 1))
    call(proc, 8, 1)
    # The component reports zero here. Measure the audio delay independently.
    return obj, proc


def run(proc, x, k):
    class Bus(c.Structure):
        _fields_ = [("channels", I), ("silence", L), ("ptr", P)]

    buf = np.zeros((6, 1024), "f")
    pointers = (P * 6)(*[s.ctypes.data for s in buf])
    buses = (Bus * 3)(*[Bus(2, 0, c.addressof(pointers) + 16 * i) for i in range(3)])
    # ProcessData with separate stereo AudioBusBuffers and no events.
    data = c.create_string_buffer(
        struct.pack(
            "@iiiiiPPPPPPP",
            0,
            0,
            1024,
            2,
            1,
            c.addressof(buses),
            c.addressof(buses) + 2 * c.sizeof(Bus),
            0,
            0,
            0,
            0,
            0,
        )
    )
    y = np.zeros_like(x)
    for j in range(0, len(x), 1024):
        n = min(len(x) - j, 1024)
        I.from_buffer(data, 8).value = n
        buf[:2, :n] = x[j : j + n]
        buf[2:4, :n] = k[j : j + n]
        check(call(proc, 9, data))
        y[j : j + n] = buf[4, :n]
    return y


def close(obj, proc):
    call(proc, 8, 0)
    call(obj, 11, 0)
    call(proc, 2)
    call(obj, 4)
    call(obj, 2)


def timing(state):
    """Read gain from a DC carrier while the external key plays a 25 ms tone."""
    obj, proc = load(state)
    try:
        key = np.zeros(48000, "f")
        key[9600:10800] = 0.7 * np.sin(np.arange(1200) * 2 * np.pi * 240 / 48000)
        gain = run(proc, np.full_like(key, 0.05), key)[240:] / 0.05
        plateau = np.flatnonzero(gain > 0.99)
        first, last = plateau[0], plateau[-1]
        print(
            "Burst start to open (ms)",
            (first - 9600) / 48,
            "burst end to release (ms)",
            (last - 10800) / 48,
            "gain 50 ms later",
            gain[last + 2400],
        )
    finally:
        close(obj, proc)


def render(i):
    state = Path(f"{i}.component").read_bytes()
    if i in (7, 15):
        timing(state)
    probe = np.fromfile("probe.raw", "f")
    obj, proc = load(state)
    try:
        run(proc, probe, probe).tofile(f"{i}.probe")
    finally:
        close(obj, proc)
    obj, proc = load(state)
    try:
        dry = np.memmap(f"{i}.raw", "f", "r")
        key = np.memmap(f"{i}.key", "f", "r") if i in [7, 15] else dry
        with open(f"{i}.wet", "wb") as wet:
            for a in range(0, len(dry), 480000):
                before = time.process_time()
                run(proc, dry[a : a + 480000], key[a : a + 480000]).tofile(wet)
                time.sleep(10 * (time.process_time() - before))
    finally:
        close(obj, proc)


if __name__ == "__main__":
    for i in [6, 7, 14, 15, 30, 35]:
        render(i)
