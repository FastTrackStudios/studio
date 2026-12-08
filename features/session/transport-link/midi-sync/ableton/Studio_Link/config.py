"""Studio Link's ports. Where Studio is isn't here: a Studio says it
(`/studio/hello`, `studio connect-ableton <this computer>`), and it's kept
in settings.json beside this script."""

#: Where Studio's commands and hellos come in (the Studio Follow device
#: takes commands on it too: whoever holds it does them).
COMMANDS = 9001
#: A copy of every message to another (host, port), always (for measuring
#: against the device); None for none.
MEASURE = None
