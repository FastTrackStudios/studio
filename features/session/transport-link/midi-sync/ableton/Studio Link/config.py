"""Where Studio is. Edit, then pick the surface again (or restart Live)."""

#: Studio's machine and the port it follows on (battleship, over the cable).
HOST = "192.168.1.128"
PORT = 9000
#: Where Studio's commands come in (the Studio Follow device uses it too:
#: whoever holds it is Studio's source).
COMMANDS = 9001
#: A copy of every message to another (host, port), always (for measuring
#: against the device); None for none.
MEASURE = None
