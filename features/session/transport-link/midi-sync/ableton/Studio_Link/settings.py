"""Where Studio is, as the last Studio's hello said: kept in settings.json
beside this script, so it survives Live starting again. Pure: no Live, so
it's tested outside Live (`tests.py`).
"""

import json
import os

#: The file, beside the script.
FILE = "settings.json"


def path_beside(script):
    return os.path.join(os.path.dirname(os.path.abspath(script)), FILE)


def load(path):
    """(host, port) kept at `path`, or None (none kept, or not readable)."""
    try:
        with open(path) as kept:
            data = json.load(kept)
        host, port = data["host"], data["port"]
    except (OSError, ValueError, KeyError, TypeError):
        return None
    if not isinstance(host, str) or not host.strip() or not isinstance(port, int) or not 0 < port < 65536:
        return None
    return (host, port)


def save(path, target):
    """Keep (host, port) at `path`, whole or not at all."""
    host, port = target
    partial = path + ".partial"
    with open(partial, "w") as kept:
        json.dump({"host": host, "port": port}, kept)
    os.replace(partial, path)


class Target(object):
    """Where the transport goes: what's kept, then each hello."""

    def __init__(self, path):
        self.path = path
        self.to = load(path)

    def hello(self, to):
        """A Studio said where it is: kept if new. True when it moved."""
        if to == self.to:
            return False
        self.to = to
        try:
            save(self.path, to)
        except OSError:
            pass  # sent there all the same until Live closes
        return True
