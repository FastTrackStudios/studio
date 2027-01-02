"""Tests for pr-verify.py: `python3 -I -m unittest discover scripts`.

`just pr-merge` merges on what these decide, so it is tested with plain data and a fake `gh`: no cargo, no network.
"""

import importlib.util
import json
import sys
import types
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


pv = load("pr-verify.py")
ci_tests = load("ci-tests.py")

SHA = "a" * 40


def step(name, state="success", description="ok", seconds=1.0, output=""):
    return pv.Step(name, state, description, seconds, output)


def run(steps, **kw):
    r = pv.Run(pr=7, sha=SHA, base="b" * 40, host="thebattleship", mode=kw.pop("mode", "verify"), **kw)
    r.steps = steps
    r.finished = r.started + 65
    return r


class Docs(unittest.TestCase):
    def test_markdown_alone_is_docs_only(self):
        self.assertTrue(pv.docs_only(["docs/a.md", "README.md", ".changes/x.md"], lambda p: False))

    def test_any_other_file_is_not(self):
        self.assertFalse(pv.docs_only(["docs/a.md", "scripts/x.py"], lambda p: False))
        self.assertFalse(pv.docs_only(["docs/signal/blocks.json"], lambda p: False))

    def test_a_markdown_file_a_rust_source_names_is_not(self):
        self.assertFalse(pv.docs_only(["docs/ignition/REFERENCE.md"], lambda p: p.endswith("REFERENCE.md")))

    def test_an_empty_diff_is_not_docs(self):
        self.assertFalse(pv.docs_only([], lambda p: False))


def plan(kind, names=(), state="required"):
    selection = {"kind": kind}
    if kind == "packages":
        selection["packages"] = [{"name": n} for n in names]
    return {"work": {"cargo.test": {"state": state, "scope": {"kind": "cargo", "selection": selection}}}}


class Rail(unittest.TestCase):
    def test_a_narrow_plan_names_its_packages(self):
        self.assertEqual(pv.rail_selection(plan("packages", ["b", "a"]), "cargo.test"), ("packages", ["a", "b"]))

    def test_the_workspace_scope_is_not_narrowed(self):
        self.assertEqual(pv.rail_selection(plan("workspace"), "cargo.test"), ("workspace", []))

    def test_a_skipped_or_missing_work_item_is_none(self):
        self.assertEqual(pv.rail_selection(plan("workspace", state="skipped"), "cargo.test")[0], "none")
        self.assertEqual(pv.rail_selection({"work": {}}, "cargo.test")[0], "none")

    def test_an_unknown_scope_widens(self):
        self.assertEqual(pv.rail_selection(plan("something-new"), "cargo.test")[0], "workspace")


def metadata():
    """app -> view -> contract; lib -> contract; the root has no package of its own."""
    ids = {n: f"{n} 0.1 (path+file:///w/{d})" for n, d in {"contract": "foundation/contract", "view": "features/view", "lib": "features/lib", "app": "apps/app", "outside": "other/outside"}.items()}
    deps = {"view": ["contract"], "lib": ["contract"], "app": ["view"], "contract": [], "outside": []}
    return {
        "workspace_root": "/w",
        "workspace_members": [i for n, i in ids.items() if n != "outside"],
        "packages": [{"id": i, "name": n, "manifest_path": f"/w/{ {'contract': 'foundation/contract', 'view': 'features/view', 'lib': 'features/lib', 'app': 'apps/app', 'outside': 'other/outside'}[n] }/Cargo.toml"} for n, i in ids.items()],
        "resolve": {"nodes": [{"id": ids[n], "deps": [{"pkg": ids[d]} for d in ds]} for n, ds in deps.items()]},
    }


class Affected(unittest.TestCase):
    def test_a_changed_file_names_its_package_and_everything_above_it(self):
        a = pv.affected_packages(metadata(), ["foundation/contract/src/lib.rs"])
        self.assertEqual(a.changed, ["contract"])
        self.assertEqual(a.dependents, ["app", "contract", "lib", "view"])
        self.assertFalse(a.everything)

    def test_a_leaf_has_no_dependents(self):
        a = pv.affected_packages(metadata(), ["apps/app/src/main.rs"])
        self.assertEqual((a.changed, a.dependents), (["app"], ["app"]))

    def test_the_longest_directory_wins_and_a_prefix_is_not_a_match(self):
        a = pv.affected_packages(metadata(), ["features/viewer/src/lib.rs", "features/view/src/lib.rs"])
        self.assertEqual(a.changed, ["view"])

    def test_files_outside_every_package_name_none(self):
        a = pv.affected_packages(metadata(), ["docs/a.md", "scripts/x.py", ".github/workflows/ci.yml"])
        self.assertEqual((a.changed, a.dependents, a.everything), ([], [], False))

    def test_a_global_file_is_everything(self):
        self.assertTrue(pv.affected_packages(metadata(), ["Cargo.lock"]).everything)

    def test_a_package_outside_the_workspace_is_ignored(self):
        self.assertEqual(pv.affected_packages(metadata(), ["other/outside/src/lib.rs"]).changed, [])


class Fmt(unittest.TestCase):
    def test_clean_files_are_green(self):
        state, description, _ = pv.judge_fmt([pv.FmtFile("a.rs", True, True)])
        self.assertEqual(state, "success")
        self.assertIn("0 newly unformatted", description)

    def test_a_file_that_was_clean_and_is_not_is_red(self):
        state, _, detail = pv.judge_fmt([pv.FmtFile("a.rs", False, True)])
        self.assertEqual(state, "failure")
        self.assertIn("a.rs", detail)

    def test_a_new_unformatted_file_is_red(self):
        self.assertEqual(pv.judge_fmt([pv.FmtFile("new.rs", False, None)])[0], "failure")

    def test_a_file_unformatted_before_is_reported_not_red(self):
        state, description, detail = pv.judge_fmt([pv.FmtFile("old.rs", False, False)])
        self.assertEqual(state, "success")
        self.assertIn("1 already unformatted", description)
        self.assertIn("old.rs", detail)

    def test_a_rustfmt_that_prints_a_difference_and_exits_0_found_the_file_unformatted(self):
        # What rustfmt does with a file on stdin. Stood in for by a script: these tests need no toolchain.
        import tempfile

        with tempfile.TemporaryDirectory() as folder:
            rustfmt = Path(folder) / "rustfmt"
            rustfmt.write_text("#!/bin/sh\nif grep -q 'fn  x'; then echo 'Diff in <stdin>:1:'; fi\n")
            rustfmt.chmod(0o755)
            self.assertTrue(pv.rustfmt_clean("fn x() {}\n", str(rustfmt), "2024", Path(folder)))
            self.assertFalse(pv.rustfmt_clean("fn  x( ){ }\n", str(rustfmt), "2024", Path(folder)))
            rustfmt.write_text("#!/bin/sh\ncat >/dev/null; echo 'error: expected item' >&2; exit 1\n")
            self.assertFalse(pv.rustfmt_clean("fn", str(rustfmt), "2024", Path(folder)), "one that doesn't parse isn't clean")

    def test_no_rust_touched_is_green(self):
        self.assertEqual(pv.judge_fmt([])[0], "success")


def finding(file, level="warning", primary=True, rendered="warning: x"):
    return {"message": {"level": level, "rendered": rendered, "message": "x", "spans": [{"file_name": file, "is_primary": primary}]}}


class Clippy(unittest.TestCase):
    def test_a_finding_in_a_changed_file_is_red(self):
        state, _, detail = pv.judge_clippy([finding("a.rs", rendered="error: mine")], 101, {"a.rs"})
        self.assertEqual(state, "failure")
        self.assertIn("mine", detail)

    def test_a_finding_elsewhere_is_reported_not_red(self):
        state, description, _ = pv.judge_clippy([finding("old.rs")], 101, {"a.rs"})
        self.assertEqual(state, "success")
        self.assertIn("1 elsewhere", description)

    def test_failed_build_after_unrelated_findings_is_red(self):
        elsewhere = finding("old.rs", level="error")
        finished = {"reason": "build-finished", "success": False}
        self.assertEqual(pv.judge_clippy([elsewhere, finished], 101, {"new.rs"})[0], "failure")

    def test_cargo_stderr_cannot_hide_a_crate_that_did_not_compile(self):
        import tempfile
        from unittest.mock import patch

        with tempfile.TemporaryDirectory() as tmp, patch.object(pv.subprocess, "Popen") as launch:
            checks = pv.Checks(Path(tmp), run([]), Path(tmp), ["new.rs"])
            checks.scope = lambda _: ("workspace", [], "test")
            child = launch.return_value.__enter__.return_value
            child.stdout = [
                json.dumps(dict(finding("old.rs", level="error"), reason="compiler-message")) + "\n",
                "error: could not compile `bass-channel-dsp` (lib) due to 3 previous errors\n",
            ]
            child.wait.return_value = 101
            result = step("clippy")
            checks.clippy(result)
            args = launch.call_args.args[0]
            self.assertEqual(args[-4:], ["--", "--no-deps", "-D", "warnings"])
            self.assertEqual(result.state, "failure")
            self.assertIn("bass-channel-dsp", result.output)

    def test_strict_makes_every_finding_red(self):
        self.assertEqual(pv.judge_clippy([finding("old.rs")], 101, {"a.rs"}, strict=True)[0], "failure")

    def test_a_secondary_span_is_not_where_the_finding_is(self):
        self.assertEqual(pv.judge_clippy([finding("a.rs", primary=False)], 0, {"a.rs"})[0], "success")

    def test_the_summary_line_without_a_span_is_not_a_finding(self):
        summary = {"message": {"level": "error", "message": "aborting due to 1 previous error", "spans": []}}
        self.assertEqual(pv.judge_clippy([summary], 0, {"a.rs"})[0], "success")

    def test_a_failed_run_that_names_nothing_is_red(self):
        self.assertEqual(pv.judge_clippy([], 101, {"a.rs"})[0], "failure")

    def test_a_clean_run_is_green(self):
        self.assertEqual(pv.judge_clippy([], 0, {"a.rs"})[0], "success")


class Counting(unittest.TestCase):
    def test_test_results_are_summed(self):
        lines = ["test result: ok. 10 passed; 0 failed; 1 ignored; 0 measured", "noise", "test result: FAILED. 5 passed; 2 failed; 0 ignored"]
        self.assertEqual(pv.count_tests(lines), (15, 2, 1))

    def test_a_description_fits_the_statuses_limit(self):
        self.assertEqual(len(pv.clip("x" * 500)), pv.DESCRIPTION_LIMIT)
        self.assertEqual(pv.clip("short"), "short")

    def test_durations(self):
        self.assertEqual((pv.duration(9.4), pv.duration(65), pv.duration(600)), ("9s", "1m05s", "10m00s"))

    def test_ci_tests_adds_packages_to_the_fast_set_once(self):
        got = ci_tests.packages_to_test(["--fast", "--also", "view,launcher-model,"])
        self.assertEqual(got, ci_tests.FAST_SET + ["view"])
        self.assertEqual(ci_tests.packages_to_test(["--fast"]), ci_tests.FAST_SET)


class Environment(unittest.TestCase):
    def test_flags_and_a_target_dir_are_refused(self):
        self.assertEqual(pv.bad_environment({"RUSTFLAGS": "-C x", "CARGO_TARGET_DIR": "/t"}), ["RUSTFLAGS", "CARGO_TARGET_DIR"])

    def test_the_devenv_shells_kache_wrapper_is_fine_another_is_not(self):
        self.assertEqual(pv.bad_environment({"RUSTC_WRAPPER": "/nix/store/abc-kache/bin/kache"}), [])
        self.assertEqual(pv.bad_environment({"RUSTC_WRAPPER": "sccache"}), ["RUSTC_WRAPPER"])

    def test_an_empty_or_unset_variable_is_fine(self):
        self.assertEqual(pv.bad_environment({"RUSTFLAGS": "", "RUSTC_WRAPPER": ""}), [])
        self.assertEqual(pv.bad_environment({}), [])

    def test_the_disk_checked_is_the_one_target_really_lives_on(self):
        import tempfile

        with tempfile.TemporaryDirectory() as tmp:
            work, big = Path(tmp, "work"), Path(tmp, "elsewhere", "target")
            work.mkdir()
            big.mkdir(parents=True)
            self.assertEqual(pv.build_disk(work), work)  # no target yet: the checkout's own disk
            (work / "target").symlink_to(big)
            self.assertEqual(pv.build_disk(work), big.resolve())


class DiskBetweenSteps(unittest.TestCase):
    def test_a_step_starts_with_room_and_not_without(self):
        self.assertEqual(pv.short_of_disk(80), "")
        self.assertEqual(pv.short_of_disk(20), "")
        why = pv.short_of_disk(7.4)
        self.assertTrue(why.startswith("not run:"))
        self.assertIn("7 GB", why)

    def test_the_mid_run_floor_is_lower_than_the_start(self):
        self.assertLess(pv.STEP_FLOOR_GB, pv.MIN_FREE_GB)

    def test_ignoring_the_disk_ignores_it_here_too(self):
        self.assertEqual(pv.short_of_disk(1, ignore=True), "")

    def test_a_step_that_could_not_start_is_not_green_so_nothing_merges(self):
        skipped = pv.Step("tests", "error", pv.short_of_disk(3))
        self.assertFalse(pv.can_merge([step("fmt"), skipped], True)[0])


class WhichSteps(unittest.TestCase):
    def test_pr_merge_runs_the_compile_and_the_cheap_gates_and_no_tests(self):
        self.assertEqual(pv.steps_to_run(False, None, False), ["fmt", "check", "clippy", "layout", "lockfile", "scripts"])
        self.assertNotIn("tests", pv.FAST_STEPS)
        self.assertNotIn("rt-check", pv.FAST_STEPS)

    def test_full_is_every_step(self):
        self.assertEqual(pv.steps_to_run(False, None, True), pv.STEPS)
        self.assertEqual(pv.STEPS[: len(pv.FAST_STEPS)], pv.FAST_STEPS)

    def test_only_and_docs_win_over_both(self):
        self.assertEqual(pv.steps_to_run(False, ["fmt"], True), ["fmt"])
        self.assertEqual(pv.steps_to_run(True, ["fmt"], True), ["docs"])

    def test_the_fast_steps_are_enough_to_merge(self):
        passed = [step(name) for name in pv.FAST_STEPS]
        self.assertTrue(pv.can_merge(passed, True)[0])

    def test_the_default_run_is_the_fast_one(self):
        import inspect
        self.assertFalse(inspect.signature(pv.run_checks).parameters["full"].default)


class AgainstTheBase(unittest.TestCase):
    NEW = [
        {"name": "devices::relay::reaches", "rerun": "-p studio-engine --test devices"},
        {"name": "devices::relay::returns", "rerun": "-p studio-engine --test devices"},
        {"name": "studio_mcp::tests::bad", "rerun": "-p studio-mcp --lib"},
    ]

    def test_one_run_per_binary_with_the_test_paths_that_binary_names(self):
        groups, unverifiable = pv.baseline_groups(self.NEW)
        self.assertEqual(unverifiable, [])
        self.assertEqual(
            groups,
            [
                ("-p studio-engine --test devices", {"relay::reaches": "devices::relay::reaches", "relay::returns": "devices::relay::returns"}),
                ("-p studio-mcp --lib", {"tests::bad": "studio_mcp::tests::bad"}),
            ],
        )

    def test_a_failure_cargo_gave_no_way_to_run_again_stays_red(self):
        _, unverifiable = pv.baseline_groups([{"name": "x::t", "rerun": ""}])
        self.assertEqual(unverifiable, ["x::t"])

    def test_libtests_lines_are_read_by_path(self):
        lines = ["running 3 tests", "test relay::reaches ... FAILED", "test relay::returns ... ok", "test other ... ignored, slow", "test result: FAILED. 1 passed"]
        self.assertEqual(pv.test_outcomes(lines), {"relay::reaches": "FAILED", "relay::returns": "ok", "other": "ignored"})

    def test_only_what_fails_on_the_base_too_is_not_the_prs(self):
        names = [f["name"] for f in self.NEW]
        on_base = {"devices::relay::reaches": "FAILED", "devices::relay::returns": "ok"}
        also, new = pv.judge_baseline(names, on_base)
        self.assertEqual(also, ["devices::relay::reaches"])
        self.assertEqual(new, ["devices::relay::returns", "studio_mcp::tests::bad"])  # passes there; isn't run there

    def test_nothing_that_ran_on_the_base_is_everything_the_prs(self):
        also, new = pv.judge_baseline(["a::b"], {})
        self.assertEqual((also, new), ([], ["a::b"]))

    def checks(self, tmp, data, outcomes):
        """A Checks whose base re-run is faked: returns it and the step. `outcomes` is what the base printed."""
        logs = Path(tmp)
        (logs / "failures.json").write_text(json.dumps(data))
        checks = pv.Checks(Path(tmp), run([]), logs, [], keep=True)
        checks.base_checkout = lambda: Path(tmp)
        calls = []

        def fake_stream(argv, cwd, log, on_line=None):
            calls.append(argv)
            for line in outcomes:
                on_line(line)
            return 1

        pv.stream = fake_stream
        return checks, calls, logs / "failures.json"

    def against(self, data, outcomes, state="failure"):
        import os
        import tempfile
        from unittest import mock
        saved = pv.stream
        try:
            # However full this machine's disk is: how much is free has its own tests.
            with tempfile.TemporaryDirectory() as tmp, mock.patch.dict(os.environ, PR_VERIFY_IGNORE_DISK="1"):
                checks, calls, failures = self.checks(tmp, data, outcomes)
                red = pv.Step("tests", state, "582 passed, 4 failed", output="boom")
                checks.against_base(red, failures, (582, 4, 0))
                return red, calls, checks
        finally:
            pv.stream = saved

    def data(self, **kw):
        return {"unknown": self.NEW, "crashed": [], "timed_out": [], "compile_errors": 0, **kw}

    def test_failures_that_also_fail_on_the_base_make_the_step_green_and_are_listed(self):
        outcomes = ["test relay::reaches ... FAILED", "test relay::returns ... FAILED", "test tests::bad ... FAILED"]
        red, calls, checks = self.against(self.data(), outcomes)
        self.assertEqual(red.state, "success")
        self.assertIn("also failing on main", red.description)
        self.assertEqual(red.output, "")
        self.assertIn("`devices::relay::reaches`", checks.run.note)
        self.assertEqual(len(calls), 2)  # one run per binary
        self.assertIn("--rerun", calls[0])
        self.assertTrue(pv.can_merge([red], True)[0])

    def test_one_that_passes_on_the_base_keeps_the_step_red_and_is_named(self):
        outcomes = ["test relay::reaches ... FAILED", "test relay::returns ... ok", "test tests::bad ... FAILED"]
        red, _, checks = self.against(self.data(), outcomes)
        self.assertEqual(red.state, "failure")
        self.assertIn("1 new, 2 also fail", red.description)
        self.assertIn("devices::relay::returns", red.output)
        self.assertIn("boom", red.output)  # the excerpt is still there
        self.assertFalse(pv.can_merge([red], True)[0])

    def test_a_crash_a_hang_or_a_build_error_is_never_sent_to_the_base(self):
        for extra in ({"crashed": ["lighting"]}, {"timed_out": ["editing"]}, {"compile_errors": 1}):
            red, calls, _ = self.against(self.data(**extra), ["test relay::reaches ... FAILED"])
            self.assertEqual(red.state, "failure", extra)
            self.assertEqual(calls, [], extra)

    def test_no_failure_file_means_nothing_changes(self):
        import tempfile
        with tempfile.TemporaryDirectory() as tmp:
            checks = pv.Checks(Path(tmp), run([]), Path(tmp), [], keep=True)
            red = pv.Step("tests", "failure", "x", output="boom")
            checks.against_base(red, Path(tmp) / "none.json", (1, 1, 0))
            self.assertEqual((red.state, red.output), ("failure", "boom"))


class Excerpt(unittest.TestCase):
    def test_the_cause_is_shown_not_the_progress_before_it(self):
        lines = [f"   Checking crate{i}" for i in range(1000)] + ["error: failed to write x", "Caused by:", "  No space left on device"] + ["   Checking more"] * 5
        text = pv.failure_excerpt(lines)
        self.assertIn("No space left on device", text)
        self.assertNotIn("crate10", text)
        self.assertTrue(text.startswith("   Checking crate999\nerror: failed to write x"))

    def test_a_long_cascade_keeps_its_start_and_its_end(self):
        lines = ["error[E0425]: first"] + [f"noise {i}" for i in range(1000)] + ["error: could not compile `x`"]
        text = pv.failure_excerpt(lines)
        self.assertIn("error[E0425]: first", text)
        self.assertIn("could not compile", text)
        self.assertIn("lines left out", text)
        self.assertLess(len(text.splitlines()), 200)

    def test_output_with_no_error_line_is_kept_whole(self):
        self.assertEqual(pv.failure_excerpt(["a", "b"]), "a\nb")


class Comment(unittest.TestCase):
    def test_a_green_run_is_a_table_with_the_marker(self):
        text = pv.render_comment(run([step("fmt"), step("check", seconds=70)]))
        self.assertTrue(text.startswith(pv.MARKER))
        for expected in ("passed", "`local/fmt`", "`local/check`", "1m10s", "thebattleship", SHA[:10], "just pr-verify 7"):
            self.assertIn(expected, text)
        self.assertNotIn("<details>", text)

    def test_a_red_step_puts_its_output_in_a_collapsed_block(self):
        text = pv.render_comment(run([step("fmt"), step("check", "failure", "exited 101", output="error[E0425]: nope")]))
        self.assertIn("failed", text)
        self.assertIn("<details><summary><code>local/check</code>", text)
        self.assertIn("error[E0425]: nope", text)

    def test_a_merge_says_so(self):
        r = run([step("fmt")], mode="merge")
        r.merged = "Merged (squash, admin)"
        text = pv.render_comment(r)
        self.assertIn("just pr-merge 7", text)
        self.assertIn("Merged (squash, admin)", text)

    def test_output_with_backticks_cannot_close_the_block(self):
        fenced = pv.fence("a ``` b")
        self.assertTrue(fenced.startswith("````\n"))

    def test_the_comment_stays_under_githubs_limit_and_keeps_the_end_of_the_output(self):
        huge = "\n".join(f"line {i}" for i in range(200_000)) + "\nTHE END"
        text = pv.render_comment(run([step("check", "failure", "exited 1", output=huge), step("tests", "failure", "x", output=huge)]))
        self.assertLess(len(text), 65_536)
        self.assertIn("THE END", text)

    def test_a_pending_step_is_running(self):
        text = pv.render_comment(run([step("fmt"), step("check", "pending")]))
        self.assertIn("running", text)
        self.assertNotIn("passed", text.split("\n")[1])


class Summary(unittest.TestCase):
    def test_all_green_is_success(self):
        state, text = pv.summary_status(run([step("a"), step("b")]))
        self.assertEqual(state, "success")
        self.assertIn("2/2", text)
        self.assertIn("thebattleship", text)

    def test_one_red_names_it(self):
        state, text = pv.summary_status(run([step("a"), step("b", "failure")]))
        self.assertEqual(state, "failure")
        self.assertIn("failed: b", text)

    def test_an_unfinished_run_is_pending(self):
        self.assertEqual(pv.summary_status(run([step("a"), step("b", "pending")]))[0], "pending")

    def test_a_step_that_was_not_run_is_not_green(self):
        self.assertEqual(pv.summary_status(run([step("a"), step("b", "error")]))[0], "failure")


class Merging(unittest.TestCase):
    def test_every_step_green_and_the_summary_posted_merges(self):
        self.assertEqual(pv.can_merge([step("a"), step("b")], True), (True, ""))

    def test_a_red_or_unrun_step_does_not(self):
        for state in ("failure", "error", "pending"):
            ok, why = pv.can_merge([step("a"), step("b", state)], True)
            self.assertFalse(ok)
            self.assertIn("b", why)

    def test_a_pr_whose_evidence_could_not_be_posted_does_not(self):
        ok, why = pv.can_merge([step("a")], False)
        self.assertFalse(ok)
        self.assertIn("evidence", why)

    def test_no_steps_is_not_a_pass(self):
        self.assertFalse(pv.can_merge([], True)[0])

    def test_only_unfinished_runs_on_the_head_commit_are_cancelled(self):
        runs = [
            {"id": 1, "head_sha": SHA, "status": "in_progress"},
            {"id": 2, "head_sha": SHA, "status": "completed"},
            {"id": 3, "head_sha": "c" * 40, "status": "queued"},
            {"id": 4, "head_sha": SHA, "status": "queued"},
        ]
        self.assertEqual(pv.runs_to_cancel(runs, SHA), [1, 4])


class FakeGh:
    """Stands in for subprocess.run: records each `gh` call and answers from a table."""

    def __init__(self, answers=None, fail=()):
        self.calls, self.answers, self.fail = [], answers or {}, fail

    def __call__(self, argv, input=None, capture_output=True, text=True):
        self.calls.append((argv[1:], json.loads(input) if input else None))
        joined = " ".join(argv)
        code = 1 if any(f in joined for f in self.fail) else 0
        out = next((v for k, v in self.answers.items() if k in joined), "")
        return types.SimpleNamespace(returncode=code, stdout=out, stderr="boom" if code else "")


class GithubCalls(unittest.TestCase):
    def test_a_status_goes_to_the_head_commit_with_a_short_description(self):
        fake = FakeGh()
        pv.Github("o/r", fake).post_status(SHA, "local/fmt", "success", "x" * 300, "https://c")
        args, body = fake.calls[0]
        self.assertEqual(args[:3], ["api", "-X", "POST"])
        self.assertEqual(args[3], f"repos/o/r/statuses/{SHA}")
        self.assertEqual(body["context"], "local/fmt")
        self.assertEqual(body["state"], "success")
        self.assertEqual(len(body["description"]), pv.DESCRIPTION_LIMIT)
        self.assertEqual(body["target_url"], "https://c")

    def test_the_merge_is_a_squash_admin_merge_pinned_to_the_head_commit(self):
        fake = FakeGh()
        pv.Github("o/r", fake).merge(7, SHA)
        args, _ = fake.calls[0]
        self.assertEqual(args, ["pr", "merge", "7", "-R", "o/r", "--squash", "--admin", "--match-head-commit", SHA])

    def test_the_comment_is_updated_when_it_exists_and_made_when_it_does_not(self):
        fake = FakeGh({"issues/comments/9": "{}"})
        pv.Github("o/r", fake).upsert_comment(7, "body", (9, "u"))
        self.assertEqual(fake.calls[0][0][:3], ["api", "-X", "PATCH"])
        fake = FakeGh({"issues/7/comments": json.dumps({"id": 10, "html_url": "https://new"})}, fail=("PATCH",))
        self.assertEqual(pv.Github("o/r", fake).upsert_comment(7, "body", (9, "u")), (10, "https://new"))
        self.assertEqual(fake.calls[-1][0][:3], ["api", "-X", "POST"])

    def test_the_newest_marked_comment_is_ours(self):
        fake = FakeGh({"issues/7/comments": "3\thttps://a\n8\thttps://b\n"})
        self.assertEqual(pv.Github("o/r", fake).find_comment(7), (8, "https://b"))
        self.assertIsNone(pv.Github("o/r", FakeGh()).find_comment(7))

    def test_a_failing_gh_is_an_error_not_silence(self):
        with self.assertRaises(pv.GhError):
            pv.Github("o/r", FakeGh(fail=("merge",))).merge(7, SHA)

    def test_cancelling_cancels_each_unfinished_run_of_the_head_commit(self):
        listing = json.dumps({"workflow_runs": [{"id": 1, "head_sha": SHA, "status": "queued"}, {"id": 2, "head_sha": SHA, "status": "completed"}]})
        fake = FakeGh({"actions/runs?head_sha": listing})
        self.assertEqual(pv.Github("o/r", fake).cancel_runs(SHA), [1])
        self.assertEqual(fake.calls[-1][0], ["run", "cancel", "1", "-R", "o/r"])


if __name__ == "__main__":
    unittest.main()
