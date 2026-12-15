"""Tests for local-gate.py (CI's first step on a pull request): `python3 -I -m unittest discover scripts`.

It decides whether CI skips its own checks, so what makes it skip is tested with plain data.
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
    sys.modules[spec.name] = module  # @dataclass looks its module up here
    spec.loader.exec_module(module)
    return module


gate = load("local-gate.py")
pv = load("pr-verify.py")


def status(context, state="success", login="fts-forge[bot]", description=""):
    return {"context": context, "state": state, "creator": {"login": login}, "description": description}


class LocalGate(unittest.TestCase):
    GREEN = [status("local/ci-pr", description="7/7 steps passed"), status("local/fmt"), status("local/check")]

    def test_a_green_summary_from_our_account_skips_ci(self):
        skip, why = gate.skip_ci(self.GREEN)
        self.assertTrue(skip)
        self.assertIn("3 local status", why)

    def test_no_summary_runs_ci(self):
        self.assertFalse(gate.skip_ci([status("local/fmt")])[0])
        self.assertFalse(gate.skip_ci([])[0])

    def test_a_red_or_pending_step_runs_ci(self):
        for state in ("failure", "pending", "error"):
            skip, why = gate.skip_ci([status("local/clippy", state)] + self.GREEN)
            self.assertFalse(skip)
            self.assertIn("local/clippy", why)

    def test_only_the_newest_status_of_a_context_counts(self):
        reran = [status("local/ci-pr"), status("local/ci-pr", "failure")]  # newest first
        self.assertTrue(gate.skip_ci(reran)[0])
        regressed = [status("local/ci-pr", "pending"), status("local/ci-pr")]
        self.assertFalse(gate.skip_ci(regressed)[0])

    def test_a_status_from_another_account_does_not_count(self):
        skip, why = gate.skip_ci([status("local/ci-pr", login="someone-else")] + self.GREEN[1:])
        self.assertFalse(skip)
        self.assertIn("local/ci-pr", why)

    def test_other_contexts_are_not_ours(self):
        self.assertFalse(gate.skip_ci([status("ci/other"), status("PR checks")])[0])
        self.assertTrue(gate.skip_ci(self.GREEN + [status("ci/other", "failure", login="x")])[0])

    def test_the_accounts_are_the_ones_the_runner_pool_trusts(self):
        ci = (HERE.parent / ".github" / "workflows" / "ci.yml").read_text()
        for login in gate.ALLOWED:
            self.assertIn(login, ci)

    def test_the_contexts_pr_verify_posts_are_the_ones_the_gate_reads(self):
        self.assertEqual(pv.SUMMARY, gate.SUMMARY)
        self.assertTrue(all(pv.Step(n).context.startswith("local/") for n in pv.STEPS))


if __name__ == "__main__":
    unittest.main()
