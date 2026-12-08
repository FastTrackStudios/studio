"""Studio Link: Live's transport to Studio and Studio's commands to Live, as a
Control Surface, so it works in every set without being added to one.

- Every 10 ms (a `Live.Base.Timer` on Live's main thread, where the Live API
  may be called; Live's own ~100 ms `update_display` if there's no timer),
  and at once on play, stop, a tempo or signature change: the transport as
  `/studio/follow`, stamped by this machine's monotonic clock when read.
- Studio's `/studio/command` on UDP `COMMANDS` (the first port of the list
  free here, and any earlier one that frees later), done as Studio Follow does
  them: a seek sets the start marker then the song time; `play_at` seeks
  so, then starts; `play` continues; `stop` stops.
- Where it sends: nowhere until a Studio says hello (`/studio/hello <host>
  <port>` on `COMMANDS`, `studio connect-ableton <this computer>`), then
  there, kept in settings.json beside this script across Live restarts. A
  `/studio/ping` (a Studio looking for Lives, by broadcast) and a hello are
  answered (`/studio/pong`, from the port it came in on) with this
  computer's name, Live's version, where it sends and that port.
- One sender at a time: with the Studio Follow device on the Main track
  (it reads the transport on the audio thread, a buffer sooner), this sends
  nothing; without it, this is Studio's source, within a second. Commands
  are done by whichever holds the command port (both do them alike): a
  device loaded after this took the port is deaf to them, and this does
  them instead.
"""

import socket
import time

import Live
from _Framework.ControlSurface import ControlSurface

from . import osc, settings
from .config import COMMANDS, MEASURE

#: The command ports, in the order they're wanted (a lone port still works).
PORTS = tuple(COMMANDS) if isinstance(COMMANDS, (tuple, list)) else (COMMANDS,)

#: How often the transport is read and sent, ms.
EVERY_MS = 10
#: How often the set is looked at again (the device, the command port), s.
RETRY_S = 1.0
#: The device that, on the Main track, is Studio's source instead.
DEVICE = "Studio Follow"


class StudioLink(ControlSurface):
    def __init__(self, c_instance):
        super(StudioLink, self).__init__(c_instance)
        self._out = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self._out.setblocking(False)
        #: (port, socket) held, in PORTS order.
        self._commands = []
        self._tried = 0.0
        self._device = False
        self._origin = time.perf_counter()
        self._sent = 0
        self._target = settings.Target(settings.path_beside(__file__))
        self._song = self.song()
        for name in ("is_playing", "tempo", "signature_numerator", "signature_denominator"):
            getattr(self._song, "add_%s_listener" % name)(self._send)
        self._song.add_current_song_time_listener(self._moved)
        self._timer = None
        self._ticked = False
        try:
            self._timer = Live.Base.Timer(callback=self._tick, interval=EVERY_MS, repeat=True)
            self._timer.start()
        except Exception as why:  # an older Live: the display tick only
            self._timer = None
            self.log_message("Studio Link: no timer (%s), sending every display tick" % why)
        self._look()
        to = "%s:%d" % self._target.to if self._target.to else "nowhere until a Studio says hello"
        held = ", ".join(str(port) for port, _ in self._commands) or "none yet (trying %s)" % ", ".join(str(port) for port in PORTS)
        self.log_message("Studio Link: to %s, commands on %s%s" % (to, held, ", measuring" if MEASURE else ""))

    # ── the command port, and with it being Studio's source ─────────────

    def _look(self):
        """Is the device on Main? Take the command port when it's free."""
        self._tried = time.perf_counter()
        try:
            device = any(DEVICE in d.name for d in self._song.master_track.devices)
        except Exception:
            device = False
        if device != self._device:
            self._device = device
            self.log_message("Studio Link: %s" % ("quiet: Studio Follow is on Main" if device else "Studio's source"))
        self._claim()

    def _claim(self):
        """Take the first command port that's free; holding a later one,
        try the earlier ones again (and keep the later one too, so a Studio
        already on it isn't cut off)."""
        best = PORTS.index(self._commands[0][0]) if self._commands else len(PORTS)
        for index, port in enumerate(PORTS[:best]):
            probe = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
            try:
                probe.bind(("0.0.0.0", port))
            except (OSError, socket.error):
                probe.close()
                continue
            probe.setblocking(False)
            self._commands.insert(0, (port, probe))
            taken = [p for p, _ in self._commands]
            if index > 0:
                self.log_message("Studio Link: port %s taken by something else, commands on %d" % (", ".join(str(p) for p in PORTS[:index]), port))
            self.log_message("Studio Link: Studio's commands are ours (port %s)" % ", ".join(str(p) for p in taken))
            return

    def _active(self):
        return not self._device

    # ── out ─────────────────────────────────────────────────────────────

    def _message(self):
        song = self._song
        stamp_ms = (time.perf_counter() - self._origin) * 1000.0
        return osc.follow(stamp_ms, song.current_song_time, song.is_playing, song.tempo, song.signature_numerator, song.signature_denominator)

    def _send(self):
        packet = self._message()
        if self._active() and self._target.to:
            self._post(packet, self._target.to)
        if MEASURE:
            self._post(packet, MEASURE)

    def _post(self, packet, to):
        try:
            self._out.sendto(packet, to)
            self._sent += 1
        except OSError:
            pass  # unreachable for now: the next tick tries again

    def _moved(self):
        # A seek while stopped is told at once; playing, the timer tells it.
        if not self._song.is_playing:
            self._send()

    # ── in ──────────────────────────────────────────────────────────────

    def _hear(self):
        for port, held in self._commands:
            self._hear_on(port, held)

    def _hear_on(self, port, held):
        while True:
            try:
                packet, sender = held.recvfrom(512)
            except (BlockingIOError, OSError, socket.error):
                return
            heard = osc.command(packet)
            if heard is not None:
                self._do(*heard)
                continue
            to = osc.hello(packet)
            if to is not None:
                if self._target.hello(to):
                    self.log_message("Studio Link: to %s:%d (said by %s)" % (to[0], to[1], sender[0]))
                self._send()
            # A hello is answered too: the Studio knows Live heard it, even
            # when the transport can't get back (its firewall).
            if to is not None or osc.is_ping(packet):
                # From the port it came in on, saying it: the Studio
                # controls Live there.
                try:
                    quiet = "Studio Follow is on Main" if self._device else None
                    held.sendto(osc.pong(socket.gethostname(), self._version(), self._target.to, port, quiet), sender)
                    self._sent += 1
                except (OSError, socket.error):
                    pass

    def _version(self):
        try:
            app = Live.Application.get_application()
            return "Live %d.%d.%d" % (app.get_major_version(), app.get_minor_version(), app.get_bugfix_version())
        except Exception:
            return "Live"

    def _do(self, verb, beats):
        song = self._song
        if verb == "stop":
            song.stop_playing()
        elif verb == "play":
            song.continue_playing()
        else:
            # The start marker first: play starts from it.
            try:
                song.start_time = beats
            except Exception:
                pass
            song.current_song_time = beats
            if verb == "play_at":
                song.start_playing()
        self._send()

    # ── the clock ───────────────────────────────────────────────────────

    def _tick(self):
        if not self._ticked:
            self._ticked = True
            self.log_message("Studio Link: the 10 ms timer runs")
        self._hear()
        self._send()
        if time.perf_counter() - self._tried > RETRY_S:
            self._look()

    def update_display(self):
        super(StudioLink, self).update_display()
        if self._timer is None:
            self._tick()
        else:
            # Live's display tick (~100 ms) always runs; a Timer on some
            # machines never fires. Read Studio's hellos, pings and commands
            # here too, so Studio Link answers either way.
            self._hear()
            if not self._ticked:
                self._send()

    def disconnect(self):
        if self._timer is not None:
            self._timer.stop()
        for name in ("is_playing", "tempo", "signature_numerator", "signature_denominator"):
            remove = getattr(self._song, "remove_%s_listener" % name)
            if getattr(self._song, "%s_has_listener" % name)(self._send):
                remove(self._send)
        if self._song.current_song_time_has_listener(self._moved):
            self._song.remove_current_song_time_listener(self._moved)
        for held in [held for _, held in self._commands] + [self._out]:
            if held is not None:
                held.close()
        self.log_message("Studio Link: off (%d messages sent)" % self._sent)
        super(StudioLink, self).disconnect()
