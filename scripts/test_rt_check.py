"""Tests for rt-check.py: `python3 -I -m unittest discover scripts`.

`just rt-check` is only as good as its finding every allocation test, so what it
finds, what it runs and what it calls red are tested on a made-up tree and on the
real one, with no cargo.
"""

import importlib.util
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


rt = load("rt-check.py")

GUARDED = """
architect::rt::count_allocations!();

#[test]
fn a_block_allocates_nothing() {
    architect::rt::assert_no_alloc(|| process());
}

#[test]
fn the_sound_is_a_sine() {}

#[test]
#[ignore = "allocates: the reverb grows its tail"]
fn the_tail_never_allocates() {
    architect::rt::assert_no_alloc(|| process());
}
"""

HIDDEN = """
#[test]
fn it_plays() {
    architect::rt::assert_no_alloc(|| process());
}
"""

NO_TEST_NAMED = """
fn run() {
    architect::rt::assert_no_alloc(|| process());
}

#[test]
fn it_sounds() {
    run();
}
"""


ON_A_MAC = """
#![cfg(target_os = "macos")]

architect::rt::count_allocations!();

#[test]
fn an_audio_unit_never_allocates() {
    architect::rt::assert_no_alloc(|| process());
}
"""

ONE_TEST_ON_A_MAC = """
#[test]
fn a_block_allocates_nothing() {
    architect::rt::assert_no_alloc(|| process());
}

#[cfg(target_os = "macos")]
#[test]
fn a_unit_allocates_nothing() {
    architect::rt::assert_no_alloc(|| process());
}
"""


def tree(files: dict[str, str]):
    folder = tempfile.TemporaryDirectory()
    root = Path(folder.name)
    for name, text in files.items():
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_text(text)
    return folder, root


def manifest(name: str, extra: str = "") -> str:
    return f'[package]\nname = "{name}"\nversion = "0.0.0"\n{extra}'


class Finding(unittest.TestCase):
    def guards(self, files: dict[str, str]):
        folder, root = tree(files)
        self.addCleanup(folder.cleanup)
        sources = [Path(name) for name in files if name.endswith(".rs")]
        return rt.find_guards(root, sources)

    def test_a_file_that_counts_the_allocator_is_found_with_its_target_and_tests(self):
        [guard] = self.guards({"a/Cargo.toml": manifest("a"), "a/tests/no_alloc.rs": GUARDED})
        self.assertEqual((guard.package, guard.target), ("a", "no_alloc"))
        self.assertEqual(guard.tests, ["a_block_allocates_nothing", "the_sound_is_a_sine", "the_tail_never_allocates"])
        self.assertEqual(guard.ignored, ["the_tail_never_allocates"])
        self.assertEqual(guard.named(), ["a_block_allocates_nothing", "the_tail_never_allocates"])

    def test_a_target_in_a_folder_is_the_folder_and_its_support_files_are_not_targets(self):
        guards = self.guards(
            {
                "a/Cargo.toml": manifest("a"),
                "a/tests/it/main.rs": "mod no_alloc;",
                "a/tests/it/no_alloc.rs": GUARDED,
                "a/tests/support/mod.rs": GUARDED,
            }
        )
        self.assertEqual([(g.path.as_posix(), g.target) for g in guards], [("a/tests/it/no_alloc.rs", "it")])

    def test_a_target_file_with_its_modules_in_a_folder_of_its_name_is_that_target(self):
        guards = self.guards(
            {
                "a/Cargo.toml": manifest("a"),
                "a/tests/integration.rs": "mod integration { mod host; }",
                "a/tests/integration/host.rs": GUARDED,
                "a/tests/support/mod.rs": GUARDED,
            }
        )
        self.assertEqual([(g.path.as_posix(), g.target) for g in guards], [("a/tests/integration/host.rs", "integration")])

    def test_a_custom_test_target_keeps_its_name(self):
        [guard] = self.guards(
            {
                "a/Cargo.toml": manifest("a", '[[test]]\nname = "rt"\npath = "tests/odd/place.rs"\n'),
                "a/tests/odd/place.rs": GUARDED,
            }
        )
        self.assertEqual(guard.target, "rt")

    def test_a_librarys_own_tests_are_run_with_lib(self):
        [guard] = self.guards({"a/Cargo.toml": manifest("a"), "a/src/tests.rs": GUARDED})
        self.assertEqual((guard.package, guard.target), ("a", None))

    def test_a_seeded_test_is_a_test(self):
        seeded = "architect::rt::count_allocations!();\n\ndeterministic::test! {\n    iterations = 16;\n    fn edits_allocate_nothing(seed) {\n        architect::rt::assert_no_alloc(|| ());\n    }\n}\n\nfn helper() {}\n"
        [guard] = self.guards({"a/Cargo.toml": manifest("a"), "a/tests/no_alloc.rs": seeded})
        self.assertEqual(guard.tests, ["edits_allocate_nothing"])
        self.assertEqual(guard.direct, ["edits_allocate_nothing"])

    def test_code_that_counts_but_has_no_test_is_not_a_guard(self):
        self.assertEqual(self.guards({"a/Cargo.toml": manifest("a"), "a/src/golden.rs": "pub fn count() { allocator_calls(|| 1); }"}), [])

    def test_a_file_that_never_mentions_the_allocator_is_skipped(self):
        self.assertEqual(self.guards({"a/Cargo.toml": manifest("a"), "a/tests/play.rs": "#[test]\nfn it_plays() {}"}), [])


class Naming(unittest.TestCase):
    def guards(self, files: dict[str, str]):
        folder, root = tree(files)
        self.addCleanup(folder.cleanup)
        return rt.find_guards(root, [Path(name) for name in files if name.endswith(".rs")])

    def test_a_guard_named_for_it_is_fine(self):
        self.assertEqual(rt.problems(self.guards({"a/Cargo.toml": manifest("a"), "a/tests/no_alloc.rs": GUARDED})), [])

    def test_a_test_that_guards_without_alloc_in_its_name_would_be_missed(self):
        found = rt.problems(self.guards({"a/Cargo.toml": manifest("a"), "a/tests/play.rs": HIDDEN}))
        self.assertTrue(any("`it_plays` calls the allocation guard" in problem for problem in found), found)

    def test_a_file_whose_helper_guards_needs_a_test_named_for_it(self):
        [problem] = rt.problems(self.guards({"a/Cargo.toml": manifest("a"), "a/tests/play.rs": NO_TEST_NAMED}))
        self.assertIn("no test in it has `alloc` in its name", problem)

    def test_every_allocation_test_in_this_repository_is_found_by_its_name(self):
        guards = rt.find_guards()
        self.assertEqual(rt.problems(guards), [])
        # The entry points the check exists for: if one stops being found, this says which.
        found = {(g.package, name) for g in guards for name in g.named()}
        for entry in [
            ("studio-engine", "the_graph_never_allocates_or_frees_while_it_is_being_rebuilt"),
            ("signal-engine", "processing_allocates_nothing_while_the_chain_is_changed"),
            ("clap-host", "a_block_allocates_nothing_while_another_thread_sends_values"),
            ("render-ahead-player", "a_block_allocates_nothing"),
        ]:
            self.assertIn(entry, found)


class Running(unittest.TestCase):
    def test_one_cargo_run_for_the_targets_of_the_packages_that_hold_them_and_one_for_unit_tests(self):
        folder, root = tree(
            {
                "a/Cargo.toml": manifest("a"),
                "a/tests/no_alloc.rs": GUARDED,
                "b/Cargo.toml": manifest("b"),
                "b/tests/play.rs": GUARDED,
                "c/Cargo.toml": manifest("c"),
                "c/src/tests.rs": GUARDED,
            }
        )
        self.addCleanup(folder.cleanup)
        guards = rt.find_guards(root, [Path(p) for p in ("a/tests/no_alloc.rs", "b/tests/play.rs", "c/src/tests.rs")])
        integration, units = rt.commands(guards)
        self.assertEqual(
            integration,
            ["cargo", "test", "--locked", "--no-fail-fast", "-p", "a", "-p", "b", "--test", "no_alloc", "--test", "play", "--", "alloc"],
        )
        self.assertEqual(units, ["cargo", "test", "--locked", "--no-fail-fast", "-p", "c", "--lib", "--", "alloc"])

    def guards(self):
        folder, root = tree({"a/Cargo.toml": manifest("a"), "a/tests/no_alloc.rs": GUARDED})
        self.addCleanup(folder.cleanup)
        return rt.find_guards(root, [Path("a/tests/no_alloc.rs")])

    def test_every_test_ran_and_the_ignored_one_is_listed_with_its_reason(self):
        lines = [
            "test no_alloc::a_block_allocates_nothing ... ok",
            "test no_alloc::the_tail_never_allocates ... ignored, allocates: the reverb grows its tail",
        ]
        code, report = rt.judge(self.guards(), lines, 0)
        self.assertEqual(code, 0)
        self.assertIn("1 allocation tests passed, 1 ignored, 0 failed, 2 expected", report[0])
        self.assertIn("  the_tail_never_allocates: allocates: the reverb grows its tail", report)

    def test_a_test_that_should_panic_and_did_is_a_test_that_ran(self):
        lines = [
            "test no_alloc::a_block_allocates_nothing - should panic ... ok",
            "test no_alloc::the_tail_never_allocates ... ignored",
        ]
        code, _ = rt.judge(self.guards(), lines, 0)
        self.assertEqual(code, 0)

    def test_an_allocation_is_red(self):
        lines = [
            "test no_alloc::a_block_allocates_nothing ... FAILED",
            "test no_alloc::the_tail_never_allocates ... ignored, allocates: x",
        ]
        code, report = rt.judge(self.guards(), lines, 101)
        self.assertEqual(code, 1)
        self.assertIn("  a_block_allocates_nothing", report)

    def test_a_file_gated_to_another_platform_is_found_and_named_but_not_required_to_run(self):
        folder, root = tree({"a/Cargo.toml": manifest("a"), "a/tests/apple.rs": ON_A_MAC})
        self.addCleanup(folder.cleanup)
        [guard] = rt.find_guards(root, [Path("a/tests/apple.rs")])
        self.assertEqual((guard.named(), guard.required()), (["an_audio_unit_never_allocates"], []))
        self.assertEqual(rt.problems([guard]), [])
        code, report = rt.judge([guard], [], 0)
        self.assertEqual(code, 0, report)

    def test_a_test_with_its_own_cfg_is_not_required_where_it_cannot_run_but_its_neighbours_are(self):
        folder, root = tree({"a/Cargo.toml": manifest("a"), "a/tests/no_alloc.rs": ONE_TEST_ON_A_MAC})
        self.addCleanup(folder.cleanup)
        [guard] = rt.find_guards(root, [Path("a/tests/no_alloc.rs")])
        self.assertEqual(guard.required(), ["a_block_allocates_nothing"])
        code, _ = rt.judge([guard], ["test no_alloc::a_block_allocates_nothing ... ok"], 0)
        self.assertEqual(code, 0)
        code, _ = rt.judge([guard], [], 0)
        self.assertEqual(code, 1, "the one that can run everywhere must")

    def test_a_test_that_did_not_run_is_red_even_when_cargo_says_ok(self):
        code, report = rt.judge(self.guards(), ["test no_alloc::a_block_allocates_nothing ... ok"], 0)
        self.assertEqual(code, 1)
        self.assertIn("  the_tail_never_allocates", report)

    def test_a_target_that_did_not_build_is_red(self):
        code, report = rt.judge(self.guards(), [], 101)
        self.assertEqual(code, 1)
        self.assertTrue(any("did not run" in line for line in report))


if __name__ == "__main__":
    unittest.main()
