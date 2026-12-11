"""Studio Link: a Control Surface sending Live's transport to Studio and doing
Studio's commands (see studio_link.py). Pick it in Live's Settings →
Link, Tempo & MIDI → Control Surface; no MIDI ports needed."""

from .studio_link import StudioLink


def create_instance(c_instance):
    return StudioLink(c_instance)
