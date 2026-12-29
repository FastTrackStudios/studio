"""Tests for signal-factory-check.sh: `python3 -I -m unittest discover scripts`.

What it finds missing from a made-up factory library, and that a build with
no captures passes only when asked to.
"""

import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "signal-factory-check.sh"


class FactoryCheck(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.addCleanup(self.folder.cleanup)
        self.factory = Path(self.folder.name) / "factory"
        # One named outright, one inside a state that is JSON itself.
        self.put("profiles/Rig.json", json.dumps({"state": "{captures}/Amp One/a clean.nam"}))
        inside = json.dumps({"amp": "{captures}/Amp One/a clean.nam", "cab": "{captures}/Cab/ir, 4x12.wav"})
        self.put("presets/blocks/amp-sim/Both.json", json.dumps({"state": inside}))
        self.put("captures/Amp One/a clean.nam", "x")

    def put(self, name: str, text: str):
        path = self.factory / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def check(self, **env: str) -> subprocess.CompletedProcess[str]:
        env = {**os.environ, "SIGNAL_WITHOUT_CAPTURES": "0", **env}
        return subprocess.run(["bash", str(SCRIPT), str(self.factory)], env=env, capture_output=True, text=True, check=False)

    def test_a_file_a_preset_names_that_isnt_there_fails_and_is_named(self):
        done = self.check()
        self.assertEqual(done.returncode, 1)
        self.assertIn("missing: Cab/ir, 4x12.wav", done.stderr)
        self.assertNotIn("a clean.nam", done.stderr)

    def test_every_file_there_passes(self):
        self.put("captures/Cab/ir, 4x12.wav", "x")
        done = self.check()
        self.assertEqual((done.returncode, done.stderr), (0, ""))
        self.assertIn("2 captures", done.stdout)

    def test_a_build_without_captures_passes_only_when_asked_to(self):
        done = self.check(SIGNAL_WITHOUT_CAPTURES="1")
        self.assertEqual(done.returncode, 0)
        self.assertIn("1 of the 2 files", done.stderr)

    def test_no_library_is_an_error(self):
        self.factory = self.factory / "nowhere"
        self.assertEqual(self.check(SIGNAL_WITHOUT_CAPTURES="1").returncode, 1)


if __name__ == "__main__":
    unittest.main()
