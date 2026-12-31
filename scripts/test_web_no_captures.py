"""Tests for web-no-captures.sh: `python3 -I -m unittest discover scripts`."""

import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "web-no-captures.sh"
FACTORY = SCRIPT.parent.parent / "apps/signal/web-assembly/scripts/factory-into.sh"


class NoCaptures(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.folder = Path(self.temporary.name)

    def put(self, name: str):
        path = self.folder / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("x")

    def check(self) -> subprocess.CompletedProcess[str]:
        return subprocess.run(["bash", str(SCRIPT), str(self.folder)], capture_output=True, text=True, check=False)

    def test_a_page_with_its_own_sounds_passes(self):
        self.put("engine/media/bass.wav")
        self.put("signal/factory/profiles/Rig.json")
        self.assertEqual(self.check().returncode, 0)

    def test_a_model_a_packed_model_and_a_captures_folder_fail_and_are_named(self):
        for name in ["signal/factory/a clean.nam", "assets/b.NAM.br", "signal/factory/captures/Cab/ir.wav"]:
            with self.subTest(name):
                self.setUp()
                self.put(name)
                done = self.check()
                self.assertEqual(done.returncode, 1)
                self.assertIn(name.split("/Cab")[0], done.stderr)

    def test_the_factory_goes_beside_the_page_as_its_profile_alone(self):
        subprocess.run(["bash", str(FACTORY), str(self.folder)], capture_output=True, check=True)
        files = [str(path.relative_to(self.folder)) for path in self.folder.rglob("*") if path.is_file()]
        self.assertEqual(files, ["factory/profiles/Worship.json"])


if __name__ == "__main__":
    unittest.main()
