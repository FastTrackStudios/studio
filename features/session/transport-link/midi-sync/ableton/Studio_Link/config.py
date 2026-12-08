"""Studio Link's ports. Where Studio is isn't here: a Studio says it
(`/studio/hello`, `studio connect-ableton <this computer>`), and it's kept
in settings.json beside this script."""

#: Where Studio's commands and hellos come in: the first of these free on
#: this computer (something else may hold 9001), the earlier ones tried
#: again every second. Studio says hello to each (its
#: `transport_link::COMMAND_PORTS`, the same list). The Studio Follow device
#: takes commands on 9001 too: whoever holds it does them.
COMMANDS = (9001, 47201, 47202, 47203)
#: A copy of every message to another (host, port), always (for measuring
#: against the device); None for none.
MEASURE = None
