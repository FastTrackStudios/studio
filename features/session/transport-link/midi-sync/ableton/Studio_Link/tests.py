"""The wire's tests, outside Live: python3 -I tests.py"""

import os
import shutil
import socket
import struct
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import osc  # noqa: E402
import ports  # noqa: E402
import settings  # noqa: E402


class Wire(unittest.TestCase):
    def test_a_follow_message_is_studio_follow_s(self):
        packet = osc.follow(70000.5, 8777.25, True, 122.0, 4, 4)
        self.assertEqual(packet[:24], b"/studio/follow\0\0,ffifii\0")
        stamp, beats, playing, bpm, num, den = struct.unpack(">ffifii", packet[24:])
        self.assertAlmostEqual(stamp, 70000.5 - 65536.0, places=2)
        self.assertEqual((beats, playing, bpm, num, den), (8777.25, 1, 122.0, 4, 4))
        self.assertEqual(len(packet), 48)

    def test_commands_read_as_studio_sends_them(self):
        for verb, beats in (("play", None), ("stop", None), ("seek", 8785.0), ("play_at", 4108.25)):
            self.assertEqual(osc.command(osc.encode_command(verb, beats)), (verb, beats))
        # Studio's own bytes (midi-sync's `encode_command(Stop)`).
        self.assertEqual(osc.command(b"/studio/command\0,s\0\0stop\0\0\0\0"), ("stop", None))

    def test_anything_else_is_nothing(self):
        self.assertIsNone(osc.command(osc.follow(1.0, 2.0, False, 120.0, 4, 4)))
        self.assertIsNone(osc.command(osc.encode_command("seek")), "a seek without beats")
        self.assertIsNone(osc.command(osc.encode_command("play", 3.0)), "play takes none")
        self.assertIsNone(osc.command(osc.encode_command("dance")))
        self.assertIsNone(osc.command(b"/studio/command\0,sf\0"), "cut off")
        self.assertIsNone(osc.command(b"\xff\xfe"))


class Hello(unittest.TestCase):
    def test_a_hello_reads_as_studio_sends_it(self):
        # Studio's own bytes (midi-sync's `encode_hello("192.168.1.128", 9000)`).
        studio = b"/studio/hello\0\0\0,si\0" + b"192.168.1.128\0\0\0" + struct.pack(">i", 9000)
        self.assertEqual(osc.encode_hello("192.168.1.128", 9000), studio)
        self.assertEqual(osc.hello(studio), ("192.168.1.128", 9000))
        self.assertEqual(osc.hello(osc.encode_hello(" battleship.local ", 65535)), ("battleship.local", 65535))

    def test_anything_else_is_no_hello(self):
        self.assertIsNone(osc.hello(osc.encode_hello(" ", 9000)), "no host")
        self.assertIsNone(osc.hello(osc.encode_hello("battleship", 0)), "no port")
        self.assertIsNone(osc.hello(osc.encode_command("play")))
        self.assertIsNone(osc.hello(osc.encode_hello("battleship", 9000)[:-2]), "cut off")
        self.assertIsNone(osc.command(osc.encode_hello("battleship", 9000)), "not a command either")

    def test_a_ping_is_answered_as_studio_reads_it(self):
        self.assertTrue(osc.is_ping(b"/studio/ping\0\0\0\0,\0\0\0"))
        self.assertFalse(osc.is_ping(osc.encode_hello("battleship", 9000)))
        # What midi-sync's `parse_pong` test holds as this script's bytes.
        self.assertEqual(osc.pong("voyager", "Live 12", None), b"/studio/pong\0\0\0\0,sssi\0\0\0voyager\0Live 12\0" + b"\0" * 8)
        # Quiet (the Studio Follow device on Main): why, after the port.
        quiet = osc.pong("voyager", "Live 12", None, 47201, "Studio Follow is on Main")
        self.assertEqual(quiet, b"/studio/pong\0\0\0\0,sssiis\0voyager\0Live 12\0" + b"\0" * 8 + struct.pack(">i", 47201) + b"Studio Follow is on Main\0\0\0\0")
        sends = osc.pong("voyager", "Live 12.1.5", ("192.168.1.128", 9000))
        self.assertTrue(sends.endswith(b"192.168.1.128\0\0\0" + struct.pack(">i", 9000)))


class Kept(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.mkdtemp()
        self.path = os.path.join(self.folder, settings.FILE)

    def tearDown(self):
        shutil.rmtree(self.folder)

    def test_nowhere_until_a_hello_then_there_after_a_restart(self):
        target = settings.Target(self.path)
        self.assertIsNone(target.to, "no address baked in")
        self.assertTrue(target.hello(("192.168.1.128", 9000)))
        self.assertFalse(target.hello(("192.168.1.128", 9000)), "the same again moves nothing")
        self.assertEqual(settings.Target(self.path).to, ("192.168.1.128", 9000), "Live started again")
        self.assertTrue(target.hello(("10.0.0.5", 9100)), "another Studio")
        self.assertEqual(settings.Target(self.path).to, ("10.0.0.5", 9100))
        self.assertFalse(os.path.exists(self.path + ".partial"))

    def test_a_bad_file_is_nowhere(self):
        for text in ("", "{", "[]", '{"host": "x"}', '{"host": "", "port": 9000}', '{"host": "x", "port": 70000}', '{"host": "x", "port": "9000"}'):
            with open(self.path, "w") as kept:
                kept.write(text)
            self.assertIsNone(settings.load(self.path), text)

    def test_the_file_is_beside_the_script(self):
        self.assertEqual(settings.path_beside(os.path.join(self.folder, "studio_link.py")), self.path)


class Ports(unittest.TestCase):
    def setUp(self):
        # Three ports free right now, found by asking the system, then let go.
        self.ports = []
        for _ in range(3):
            probe = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
            probe.bind(("0.0.0.0", 0))
            self.ports.append(probe.getsockname()[1])
            probe.close()
        self.held = []

    def tearDown(self):
        for held in self.held:
            held.close()

    def occupy(self, port):
        held = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        held.bind(("0.0.0.0", port))
        self.held.append(held)

    def test_the_first_port_when_it_is_free(self):
        index, port, taken = ports.first_free(self.ports)
        self.held.append(taken)
        self.assertEqual((index, port), (0, self.ports[0]))

    def test_one_port_occupied_the_next_is_used(self):
        self.occupy(self.ports[0])
        index, port, taken = ports.first_free(self.ports)
        self.held.append(taken)
        self.assertEqual((index, port), (1, self.ports[1]))
        self.assertEqual(taken.getsockname()[1], self.ports[1], "bound, not only chosen")

    def test_two_occupied_the_third_is_used(self):
        self.occupy(self.ports[0])
        self.occupy(self.ports[1])
        index, port, taken = ports.first_free(self.ports)
        self.held.append(taken)
        self.assertEqual((index, port), (2, self.ports[2]))

    def test_all_occupied_is_none(self):
        for port in self.ports:
            self.occupy(port)
        self.assertIsNone(ports.first_free(self.ports))

    def test_only_the_earlier_ones_are_tried_again(self):
        # Holding the second, looking at the first only: still taken is none.
        self.occupy(self.ports[0])
        self.assertIsNone(ports.first_free(self.ports, 1))
        index, port, taken = ports.first_free(self.ports, 2)
        self.held.append(taken)
        self.assertEqual(port, self.ports[1])


if __name__ == "__main__":
    unittest.main()
