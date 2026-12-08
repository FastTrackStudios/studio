"""The wire's tests, outside Live: python3 -I tests.py"""

import os
import struct
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import osc  # noqa: E402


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


if __name__ == "__main__":
    unittest.main()
