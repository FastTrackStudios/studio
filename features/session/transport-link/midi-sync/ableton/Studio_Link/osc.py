"""The wire, as Studio Follow (the Max for Live device) speaks it: Live's
transport out, Studio's commands in. Pure: no Live, no sockets, so it's
tested outside Live (`tests.py`).

    /studio/follow <stamp ms mod 65536> <beats> <playing> <bpm> <num> <den>
    /studio/command play | stop | seek <beats> | play_at <beats>
"""

import struct

FOLLOW = "/studio/follow"
COMMAND = "/studio/command"
#: The stamp wraps here, ms (a 32-bit float keeps it to a few µs).
STAMP_WRAP_MS = 65536.0


def _string(text):
    raw = text.encode("utf-8")
    return raw + b"\0" * (4 - len(raw) % 4)


def follow(stamp_ms, beats, playing, bpm, numerator, denominator):
    """One transport message: what Studio Follow sends."""
    return (
        _string(FOLLOW)
        + _string(",ffifii")
        + struct.pack(">ffifii", stamp_ms % STAMP_WRAP_MS, beats, 1 if playing else 0, bpm, int(numerator), int(denominator))
    )


def _read_string(packet, at):
    end = packet.index(b"\0", at)
    text = packet[at:end].decode("utf-8")
    return text, (end + 4) & ~3


def command(packet):
    """A command packet read: (verb, beats or None), or None for anything else."""
    try:
        address, at = _read_string(packet, 0)
        if address != COMMAND:
            return None
        tags, at = _read_string(packet, at)
        verb, at = _read_string(packet, at)
        beats = None
        if tags == ",sf":
            (beats,) = struct.unpack(">f", packet[at : at + 4])
        elif tags == ",sd":
            (beats,) = struct.unpack(">d", packet[at : at + 8])
        elif tags == ",si":
            (beats,) = struct.unpack(">i", packet[at : at + 4])
        elif tags != ",s":
            return None
    except (ValueError, struct.error, UnicodeDecodeError):
        return None
    if verb in ("play", "stop") and beats is None:
        return (verb, None)
    if verb in ("seek", "play_at") and beats is not None:
        return (verb, float(beats))
    return None


def encode_command(verb, beats=None):
    """A command as Studio sends it (for tests)."""
    if beats is None:
        return _string(COMMAND) + _string(",s") + _string(verb)
    return _string(COMMAND) + _string(",sf") + _string(verb) + struct.pack(">f", beats)
