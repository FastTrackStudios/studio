"""Tests for lockfile-budget.py: `python3 -I -m unittest discover scripts`.

What makes it red, what it says then, and that it never raises the budget by
itself, on made-up lockfiles. Nothing here holds this repository's own
`Cargo.lock` to its budget: that is `just lockfile-budget`'s to do.
"""

import contextlib
import importlib.util
import io
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent


def load(file: str):
    spec = importlib.util.spec_from_file_location(file.replace("-", "_").removesuffix(".py"), HERE / file)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module  # a dataclass looks its module up
    spec.loader.exec_module(module)
    return module


budget = load("lockfile-budget.py")

CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
FORK = "git+https://x.y/fork?rev=abc#abcdef"


def lock(*packages: tuple[str, ...]) -> str:
    """A lockfile of (name, version[, source]): with no source it's the workspace's own."""
    text = "version = 4\n"
    for name, version, *source in packages:
        text += f'\n[[package]]\nname = "{name}"\nversion = "{version}"\n' + "".join(f'source = "{s}"\n' for s in source)
    return text


OURS = [("session", "26.12.3"), ("time", "26.12.3")]
BEFORE = [*OURS, ("syn", "1.0.1", CRATES_IO), ("syn", "2.0.4", CRATES_IO), ("time", "0.3.1", CRATES_IO), ("rand", "0.8.5", CRATES_IO)]


class Counting(unittest.TestCase):
    def test_only_outside_packages_count(self):
        now = budget.count(budget.outside(lock(*BEFORE)))
        self.assertEqual((now.packages, now.copies), (4, {"syn": 2}), "our own `time` beside theirs is no second copy")

    def test_one_version_from_two_sources_is_two_copies(self):
        packages = budget.outside(lock(("blitz", "0.3.0", CRATES_IO), ("blitz", "0.3.0", FORK)))
        self.assertEqual(budget.count(packages).copies, {"blitz": 2})
        self.assertIn("git+https://x.y/fork?rev=abc)", budget.described("blitz", packages["blitz"]))

    def test_the_budget_reads_back_as_itself(self):
        now = budget.count(budget.outside(lock(*BEFORE)))
        self.assertEqual(budget.read(budget.render(now)), now)

    def test_a_budget_edited_by_hand_into_a_contradiction_is_refused(self):
        text = budget.render(budget.count(budget.outside(lock(*BEFORE))))
        with self.assertRaises(ValueError):
            budget.read(text + "2\trand\n")

    def test_this_repositorys_files_read(self):
        now = budget.count(budget.outside(budget.LOCK.read_text()))
        self.assertGreater(now.packages, now.repeated)
        self.assertGreater(budget.read(budget.BUDGET.read_text()).packages, 0)


class Checking(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.lock, self.budget = Path(folder.name) / "Cargo.lock", Path(folder.name) / "budget.txt"
        self.lock.write_text(lock(*BEFORE))
        self.assertEqual(self.run_it("--record")[0], 0)

    def run_it(self, *args: str, holding: list[tuple[str, ...]] | None = None) -> tuple[int, str]:
        if holding is not None:
            self.lock.write_text(lock(*holding))
        said = io.StringIO()
        with contextlib.redirect_stdout(said), contextlib.redirect_stderr(said):
            code = budget.main(["lockfile-budget.py", "--lock", str(self.lock), "--budget", str(self.budget), *args])
        return code, said.getvalue()

    def test_the_same_lockfile_is_green_and_so_is_a_new_crate_of_ours(self):
        self.assertEqual(self.run_it()[0], 0)
        self.assertEqual(self.run_it(holding=[*BEFORE, ("signal", "26.12.3")])[0], 0)

    def test_one_more_outside_package_is_red(self):
        code, said = self.run_it(holding=[*BEFORE, ("serde", "1.0.1", CRATES_IO)])
        self.assertEqual(code, 1)
        self.assertIn("5 outside packages, the budget is 4", said)
        self.assertNotIn("more often", said)

    def test_a_second_version_is_red_and_named_even_when_the_total_is_the_same(self):
        code, said = self.run_it(holding=[*BEFORE[:-1], ("time", "0.1.9", CRATES_IO)])
        self.assertEqual(code, 1)
        self.assertNotIn("outside packages, the budget", said)
        self.assertIn("2 names there more than once, the budget is 1", said)
        self.assertIn("  time: 0.1.9, 0.3.1", said)
        self.assertNotIn("  syn:", said, "it was there twice before")

    def test_a_third_version_of_a_name_is_red_by_the_total_and_named(self):
        code, said = self.run_it(holding=[*BEFORE, ("syn", "3.0.0", CRATES_IO)])
        self.assertEqual(code, 1)
        self.assertIn("  syn: 1.0.1, 2.0.4, 3.0.0", said)

    def test_fewer_is_green_and_says_how_to_lower_the_budget(self):
        code, said = self.run_it(holding=[p for p in BEFORE if p[1] != "1.0.1"])
        self.assertEqual(code, 0)
        self.assertIn("lower it with", said)
        self.run_it("--record")
        self.assertEqual(self.run_it(holding=BEFORE)[0], 1, "and once lowered, it stays lowered")

    def test_recording_a_higher_budget_is_refused_unless_told_to(self):
        more, before = [*BEFORE, ("serde", "1.0.1", CRATES_IO)], self.budget.read_text()
        self.assertEqual(self.run_it("--record", holding=more)[0], 1)
        self.assertEqual(self.budget.read_text(), before)
        self.assertEqual(self.run_it("--record", "--allow-worse")[0], 0)
        self.assertEqual(self.run_it()[0], 0)

    def test_a_budget_that_is_missing_or_does_not_read_is_never_green(self):
        self.budget.write_text("four\toutside packages\n")
        self.assertEqual(self.run_it()[0], 2)
        self.assertEqual(self.run_it("--record")[0], 2, "it can't tell whether that would raise it")
        self.budget.unlink()
        self.assertEqual(self.run_it()[0], 2)


if __name__ == "__main__":
    unittest.main()
