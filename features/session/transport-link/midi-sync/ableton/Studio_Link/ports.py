"""Which command port Studio Link takes: the first of the list that's free.
Plain sockets and nothing of Live's, so tests.py runs it outside Live."""

import socket


def first_free(ports, before=None):
    """Bind the first free UDP port of `ports` (in order) among the first
    `before` of them (all when None); returns (index, port, socket), the
    socket non-blocking, or None when each of those is taken."""
    limit = len(ports) if before is None else before
    for index, port in enumerate(ports[:limit]):
        probe = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        try:
            probe.bind(("0.0.0.0", port))
        except (OSError, socket.error):
            probe.close()
            continue
        probe.setblocking(False)
        return index, port, probe
    return None
