"""Tests for layout-gate.py and ci-tests.py: `python3 -I -m unittest discover scripts`.

The gates decide whether a pull request is green, so what makes them red or
green is tested with plain text, no cargo.
"""

import importlib.util
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent


def load(file: str):
    spec = importlib.util.spec_from_file_location(file.replace("-", "_").removesuffix(".py"), HERE / file)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


gate = load("layout-gate.py")
tests = load("ci-tests.py")

IMPL = (
    "layout: delay-engine: an implementation, and editing it recompiles {n} crates, "
    "more than impl-recompile-limit (3): {crates}. Only an assembly may depend on it"
)
REEXPORT = "layout: setlist: re-exports `people` at features/setlist/src/lib.rs:{line}. Whoever needs it should depend on it"


class LayoutGate(unittest.TestCase):
    def worse(self, now: str, before: str):
        return gate.compare(gate.problems(now), gate.problems(before))[0]

    def test_the_same_problems_are_not_worse(self):
        text = IMPL.format(n=6, crates="a, b") + "\n" + REEXPORT.format(line=45)
        self.assertEqual(self.worse(text, text), [])

    def test_a_moved_source_line_and_a_changed_crate_list_are_the_same_problem(self):
        before = IMPL.format(n=6, crates="a, b") + "\n" + REEXPORT.format(line=45)
        now = IMPL.format(n=6, crates="a, c") + "\n" + REEXPORT.format(line=99)
        self.assertEqual(self.worse(now, before), [])

    def test_a_new_problem_is_worse(self):
        before = REEXPORT.format(line=1)
        now = before + "\nlayout: other: re-exports `x` at a/b.rs:2. Whoever needs it should depend on it"
        self.assertEqual(len(self.worse(now, before)), 1)

    def test_a_higher_recompile_count_is_worse(self):
        self.assertEqual(len(self.worse(IMPL.format(n=7, crates="a"), IMPL.format(n=6, crates="a"))), 1)

    def test_fewer_problems_and_lower_counts_are_better_not_worse(self):
        before = IMPL.format(n=6, crates="a") + "\n" + REEXPORT.format(line=1)
        now = IMPL.format(n=5, crates="a")
        worse, better = gate.compare(gate.problems(now), gate.problems(before))
        self.assertEqual(worse, [])
        self.assertEqual(len(better), 2)

    def test_the_summary_line_is_not_a_problem(self):
        self.assertEqual(gate.problems("layout: 449 problem(s)\nexit 1"), {})

    def test_the_committed_baseline_reads_back_as_itself(self):
        baseline = HERE.parent / "layout-baseline.txt"
        if baseline.exists():
            known = gate.read_baseline(baseline)
            self.assertEqual(gate.read_baseline(baseline), known)
            self.assertEqual(gate.compare(known, known), ([], []))


LOG = """\
     Running unittests src/lib.rs (target/debug/deps/studio_mcp-905e15734ba0bf7b)
test tests::good ... ok
test tests::known_bad ... FAILED
test tests::new_bad ... FAILED

failures:
error: test failed, to rerun pass `-p studio-mcp --lib`
     Running tests/lighting.rs (target/debug/deps/lighting-0123456789abcdef)
test crashes ... ok
error: test failed, to rerun pass `-p studio-engine --test lighting`
   Doc-tests launcher_model
"""


class CiTests(unittest.TestCase):
    def judge(self, log: str, known: set[str], code: int = 1):
        verdict = tests.Verdict()
        verdict.feed(log.splitlines())
        return tests.judge(verdict, known, code)

    def test_a_known_failure_is_tolerated_and_a_new_one_is_red(self):
        code, report = self.judge(LOG, {"studio_mcp::tests::known_bad"})
        self.assertEqual(code, 1)
        text = "\n".join(report)
        self.assertIn("studio_mcp::tests::new_bad", text.split("NEW FAILURES:")[1])
        self.assertNotIn("studio_mcp::tests::known_bad", text.split("NEW FAILURES:")[1])

    def test_only_known_failures_is_green(self):
        log = LOG.replace("test tests::new_bad ... FAILED\n", "").replace(
            "error: test failed, to rerun pass `-p studio-engine --test lighting`\n", ""
        )
        code, _ = self.judge(log, {"studio_mcp::tests::known_bad"})
        self.assertEqual(code, 0)

    def test_a_binary_that_fails_without_a_failing_test_is_a_crash_and_red(self):
        verdict = tests.Verdict()
        verdict.feed(LOG.splitlines())
        self.assertEqual(verdict.crashed, ["lighting"])

    def test_a_compile_error_is_red(self):
        code, _ = self.judge("error: could not compile `x` (lib) due to 1 previous error", set())
        self.assertEqual(code, 1)

    def test_a_nonzero_exit_that_names_nothing_is_red(self):
        code, report = self.judge("some other output", set(), code=101)
        self.assertEqual(code, 1)
        self.assertIn("named no failing test", "\n".join(report))

    def test_a_known_failure_that_passes_now_is_reported(self):
        log = "     Running unittests src/lib.rs (target/debug/deps/studio_mcp-1)\ntest tests::fixed ... ok\n"
        code, report = self.judge(log, {"studio_mcp::tests::fixed"}, code=0)
        self.assertEqual(code, 0)
        self.assertIn("pass now", "\n".join(report))

    def test_a_known_failure_in_a_binary_that_did_not_run_is_not_reported(self):
        code, report = self.judge("", {"studio_mcp::tests::x"}, code=0)
        self.assertEqual(code, 0)
        self.assertNotIn("pass now", "\n".join(report))


if __name__ == "__main__":
    unittest.main()
