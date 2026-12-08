"""The wire, as Studio Follow (the Max for Live device) speaks it: Live's
transport out, Studio's commands in. Pure: no Live, no sockets, so it's
tested outside Live (`tests.py`).

    /studio/follow <stamp ms mod 65536> <beats> <playing> <bpm> <num> <den>
    /studio/command play | stop | seek <beats> | play_at <beats>
    /studio/hello <host> <port>     a Studio: send the transport here from now on
    /studio/ping                    a Studio looking for Lives (a broadcast)
    /studio/pong <name> <version> <sends to host> <sends to port>   the answer to either
"""

import struct

FOLLOW = "/studio/follow"
COMMAND = "/studio/command"
HELLO = "/studio/hello"
PING = "/studio/ping"
PONG = "/studio/pong"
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


def _arguments(packet, address):
    """The arguments of a message to `address` (strings, ints, floats), or None."""
    try:
        said, at = _read_string(packet, 0)
        if said != address:
            return None
        tags, at = _read_string(packet, at)
        if not tags.startswith(","):
            return None
        args = []
        for tag in tags[1:]:
            if tag == "s":
                text, at = _read_string(packet, at)
                args.append(text)
            elif tag == "i":
                (number,) = struct.unpack(">i", packet[at : at + 4])
                args.append(number)
                at += 4
            elif tag == "f":
                (number,) = struct.unpack(">f", packet[at : at + 4])
                args.append(number)
                at += 4
            else:
                return None
        return args
    except (ValueError, struct.error, UnicodeDecodeError):
        return None


def hello(packet):
    """A Studio's hello read: (host, port) to send the transport to, or None."""
    args = _arguments(packet, HELLO)
    if args is None or len(args) != 2:
        return None
    host, port = args
    if not isinstance(host, str) or not host.strip() or isinstance(port, str):
        return None
    if port != int(port) or not 0 < port < 65536:
        return None
    return (host.strip(), int(port))


def is_ping(packet):
    return _arguments(packet, PING) is not None


def pong(name, version, sends_to, commands=None, quiet=None):
    """The answer to a ping: this computer, this Live, where it sends (or
    None), the command port it heard on (left out when None), and why it
    sends no transport though it was told where (left out when it does)."""
    host, port = sends_to if sends_to else ("", 0)
    tags = ",sssi" + ("i" if commands or quiet else "") + ("s" if quiet else "")
    packet = _string(PONG) + _string(tags) + _string(name) + _string(version) + _string(host) + struct.pack(">i", int(port))
    if commands or quiet:
        packet += struct.pack(">i", int(commands or 0))
    if quiet:
        packet += _string(quiet)
    return packet


def encode_hello(host, port):
    """A hello as Studio sends it (for tests)."""
    return _string(HELLO) + _string(",si") + _string(host) + struct.pack(">i", port)


def encode_ping():
    """A ping as Studio sends it (for tests)."""
    return _string(PING) + _string(",")
