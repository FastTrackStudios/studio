"""Tests for test-gaps.py: `python3 -I -m unittest discover scripts`.

The report is only worth reading if it neither misses a test nor counts one
that never runs, so both are checked on a made-up tree, with no cargo.
"""

import importlib.util
import sys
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


gaps = load("test-gaps.py")


def manifest(name: str, kind: str = "library", rest: str = "") -> str:
    return f'[package]\nname = "{name}"\n[package.metadata.style]\nkind = "{kind}"\n{rest}'


def counted(source: str) -> tuple[int, int, int]:
    found = gaps.count_tests(source)
    return found["tests"], found["ignored"], found["doc_examples"]


class Counting(unittest.TestCase):
    def test_a_test_is_counted_however_it_is_written(self):
        for source in (
            "#[test]\nfn it_plays() {}\n",
            "    #[test]\n    #[should_panic(expected = \"no [song]\")]\n    fn it_refuses() {}\n",
            "#[tokio::test]\nasync fn it_answers() {}\n",
            '#[tokio::test(flavor = "multi_thread")]\nasync fn it_answers() {}\n',
            "proptest! {\n    #[test]\n    fn it_holds(n in 0..9) {}\n}\n",
            "carrier_conformance::suite!(new_carrier());\n",
        ):
            with self.subTest(source):
                self.assertEqual(counted(source), (1, 0, 0))

    def test_an_ignored_test_is_kept_apart_on_either_side(self):
        self.assertEqual(counted('#[test]\n#[ignore = "needs a [device]"]\nfn a() {}\n'), (0, 1, 0))
        self.assertEqual(counted("#[ignore]\n#[test]\nfn a() {}\n\n#[test]\nfn b() {}\n"), (1, 1, 0))

    def test_an_items_attributes_stay_together_across_comments_and_blank_lines(self):
        for between in ("\n", "\n\n", " // why\n", "\n// why\n", "\n/// what it does\n\n", "\n/* why,\n at length */\n", " ", "\n#[cases([1, 2])]\n"):
            with self.subTest(between):
                self.assertEqual(counted(f"#[test]{between}#[ignore]\nfn a() {{}}\n"), (0, 1, 0))
                self.assertEqual(counted(f"#[ignore]{between}#[test]\nfn a() {{}}\n"), (0, 1, 0))
        self.assertEqual(counted("#[test]\n// Not #[ignore]: it's quick.\n#[should_panic]\nfn a() {}\n"), (1, 0, 0), "an attribute in a comment isn't one")

    def test_what_only_looks_like_a_test_is_not_one(self):
        for source in ("// #[test]\n", "/// Put `#[test]` on it.\n", "#[cfg(test)]\nmod tests;\n", "#[test_case]\nfn a() {}\n"):
            with self.subTest(source):
                self.assertEqual(counted(source), (0, 0, 0))

    def test_an_example_in_the_documentation_counts_when_cargo_runs_it(self):
        self.assertEqual(counted("/// ```\n/// assert!(true);\n/// ```\nfn a() {}\n"), (0, 0, 1))
        self.assertEqual(counted("//! ```rust,should_panic\n//! panic!();\n//! ```\n"), (0, 0, 1))
        for tag in ("ignore", "text", "no_run", "toml", "rust,ignore"):
            with self.subTest(tag):
                self.assertEqual(counted(f"/// ```{tag}\n/// a\n/// ```\nfn a() {{}}\n"), (0, 0, 0))
        self.assertEqual(counted("/// ```text\n/// a\n/// ```\n///\n/// ```\n/// b();\n/// ```\n"), (0, 0, 1), "a closing fence opens nothing")


class Targets(unittest.TestCase):
    """A target's `test = false` is that target's alone."""

    TEST = "#[test]\nfn a() {}\n"

    def crate(self, rest: str, *paths: str):
        """A library crate `a` with `rest` in its manifest and one test in each of `paths`: (tests that run, switched off)."""
        files = {"a/Cargo.toml": manifest("a", rest=rest), **{f"a/{path}": self.TEST for path in paths}}
        [crate] = gaps.crates(files)
        return crate.tests, crate.switched_off

    def test_a_library_switched_off_leaves_its_integration_test_running(self):
        off = "[lib]\ntest = false\n"
        self.assertEqual(self.crate(off, "src/lib.rs", "src/tests.rs", "tests/integration.rs"), (1, 2))
        self.assertEqual(self.crate(off, "src/lib.rs", "src/main.rs", "src/bin/scan.rs"), (2, 1))

    def test_a_binary_switched_off_leaves_the_library_running(self):
        off = '[[bin]]\nname = "{}"\npath = "{}"\ntest = false\n'
        self.assertEqual(self.crate(off.format("a", "src/main.rs"), "src/lib.rs", "src/tests.rs", "src/main.rs"), (2, 1))
        self.assertEqual(self.crate(off.format("scan", "tools/scan.rs"), "src/lib.rs", "tools/scan.rs"), (1, 1))
        self.assertEqual(self.crate('[[bin]]\nname = "scan"\ntest = false\n', "src/lib.rs", "src/bin/scan.rs", "src/bin/list.rs"), (2, 1))

    def test_with_no_library_the_modules_are_the_main_binarys(self):
        self.assertEqual(self.crate("", "src/main.rs", "src/tests.rs"), (2, 0))
        self.assertEqual(self.crate('[[bin]]\nname = "tool"\npath = "src/main.rs"\ntest = false\n', "src/main.rs", "src/tests.rs", "tests/integration.rs"), (1, 2))

    def test_an_integration_test_can_be_switched_off_with_its_modules(self):
        self.assertEqual(self.crate('[[test]]\nname = "integration"\ntest = false\n', "src/lib.rs", "tests/integration/main.rs", "tests/integration/a.rs"), (1, 2))

    def test_examples_and_benches_run_theirs_only_when_told_to(self):
        self.assertEqual(self.crate("", "src/lib.rs", "examples/show.rs", "benches/speed.rs"), (1, 2))
        self.assertEqual(self.crate('[[example]]\nname = "show"\ntest = true\n', "src/lib.rs", "examples/show.rs"), (2, 0))


class Gaps(unittest.TestCase):
    TREE = {
        "Cargo.toml": "[workspace]\n",
        "a/tested/Cargo.toml": manifest("tested"),
        "a/tested/src/lib.rs": "fn a() {}\n" * 500,
        "a/tested/src/tests.rs": "#[test]\nfn a() {}\n",
        "a/bare/Cargo.toml": manifest("bare"),
        "a/bare/src/lib.rs": "fn a() {}\n" * 500,
        "a/small/Cargo.toml": manifest("small"),
        "a/small/src/lib.rs": "fn a() {}\n" * 20,
        "a/off/Cargo.toml": manifest("off", rest="[lib]\ntest = false\n"),
        "a/off/src/lib.rs": "fn a() {}\n" * 900 + "#[test]\nfn b() {}\n",
        "a/outside/Cargo.toml": manifest("outside", rest="[lib]\ntest = false\n"),
        "a/outside/src/lib.rs": "fn a() {}\n" * 400,
        "a/outside/tests/integration.rs": "#[test]\nfn b() {}\n",
        "a/pretend/Cargo.toml": manifest("pretend", "fake"),
        "a/pretend/src/lib.rs": "fn a() {}\n" * 500,
        "app/Cargo.toml": manifest("app", "app"),
        "app/src/main.rs": "fn main() {}\n" * 400,
        "app/tests/integration.rs": '#[test]\n#[ignore = "integration"]\nfn a() {}\n',
        "app/clap/Cargo.toml": manifest("app-clap", "app"),
        "app/clap/src/lib.rs": "#[test]\nfn a() {}\n" * 300,
    }

    def test_the_large_crates_with_no_test_that_runs_the_largest_first(self):
        found = gaps.gaps(gaps.crates(self.TREE), 300)
        self.assertEqual([crate.name for crate in found], ["off", "bare", "app"])
        self.assertEqual([crate.note for crate in found], ["1 in targets that don't run them", "", "1 ignored"])
        self.assertIn("small", [crate.name for crate in gaps.gaps(gaps.crates(self.TREE), 20)])

    def test_a_crate_inside_anothers_folder_keeps_its_own_lines_and_tests(self):
        found = {crate.name: crate for crate in gaps.crates(self.TREE)}
        self.assertEqual((found["app"].lines, found["app"].tests), (403, 0))
        self.assertEqual((found["app-clap"].lines, found["app-clap"].tests), (600, 300))

    def test_the_report_counts_and_names_them(self):
        found = gaps.crates(self.TREE)
        text = gaps.report(gaps.gaps(found, 300), len(found), 300)
        self.assertTrue(text.startswith("3 of 8 crates have 300 lines or more and no test that runs."), text)
        self.assertIn("a/off  (tests: 1 in targets that don't run them)", text)
        self.assertEqual(gaps.report([], 7, 300), "0 of 7 crates have 300 lines or more and no test that runs.")

    def test_it_reads_this_repository(self):
        found = {crate.name: crate for crate in gaps.crates(gaps.tracked())}
        self.assertGreater(len(found), 300)
        self.assertGreater(found["automation"].tests, 50, "a crate known to be tested")


if __name__ == "__main__":
    unittest.main()
