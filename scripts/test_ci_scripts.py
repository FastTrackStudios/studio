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

    def test_a_test_program_of_its_own_is_a_problem_and_integration_is_not(self):
        stray = gate.stray_test_programs([
            "features/a/b/c/tests/gestures.rs",
            "apps/x/tests/it/main.rs",
            "apps/x/tests/integration.rs",
            "apps/y/tests/integration/main.rs",
            "features/a/b/c/src/tests/gestures.rs",
            "features/a/b/c/tests/helpers/mod.rs",
            "spikes/p/f/tests/gain.rs",
        ])
        self.assertEqual([line.split(":")[1].strip() for line in stray], ["apps/x/tests/it/main.rs", "features/a/b/c/tests/gestures.rs"])
        self.assertEqual(len(gate.problems("\n".join(stray))), 2)

    def test_a_key_or_pointer_read_outside_the_action_list_is_counted_and_held_to_its_baseline(self):
        reads = 'onkeydown: move |e| if e.key() == Key::Enter {}\nonmousedown: move |_| {}\n// e.code() == x in a comment\nonclick: move |_| run()'
        self.assertEqual(gate.direct_inputs("features/a/b/c/src/lib.rs", reads), 2)
        self.assertEqual(gate.direct_inputs("features/a/b/c/src/tests/view.rs", reads), 0, "tests aren't counted")
        self.assertEqual(gate.direct_inputs("features/a/b/c/src/tests.rs", reads), 0)
        self.assertEqual(gate.direct_inputs("spikes/p/src/lib.rs", reads), 0)
        self.assertEqual(gate.direct_inputs("features/a/b/c/src/lib.rs", "onclick: move |_| run()"), 0, "a button isn't")
        before = gate.problems("\n".join(gate.input_problems({"features/a/src/lib.rs": reads})))
        more = gate.problems("\n".join(gate.input_problems({"features/a/src/lib.rs": reads + "\nonwheel: move |_| {}", "features/b/src/lib.rs": "onpointermove: x"})))
        worse, _ = gate.compare(more, before)
        self.assertEqual(len(worse), 2, "a file reading more, and a new file reading any")
        fewer = gate.problems("\n".join(gate.input_problems({"features/a/src/lib.rs": "onmousedown: x"})))
        worse, better = gate.compare(fewer, before)
        self.assertEqual((worse, len(better)), ([], 1))

    def reads(self, body: str) -> list[str]:
        return [what for _, what, _ in gate.inputs_of("features/a/b/c/src/lib.rs", f"fn View() -> Element {{ {body} }}")]

    def test_a_press_that_only_stops_there_is_not_an_input(self):
        for body in (
            "onmousedown: move |e| e.stop_propagation(),",
            "onpointerdown: move |event| event.prevent_default(),",
            "onpointerup: |e: PointerEvent| e.stop_propagation(),",
            "onpointermove: move |mut e: PointerEvent| { e.stop_propagation(); e.prevent_default(); },",
            "onwheel: move |e| { e.stop_propagation() }",
        ):
            with self.subTest(body):
                self.assertEqual(self.reads(body), [])

    def test_a_press_that_stops_there_and_does_anything_else_is_an_input(self):
        for body in (
            "onmousedown: move |e| { e.stop_propagation(); open.set(true); },",
            "onmousedown: move |e| { open.set(true); e.stop_propagation(); },",
            "onmousedown: move |e| { if !outside { e.stop_propagation() } },",
            "onmousedown: move |e| other.stop_propagation(),",
            "onmousedown: move |e| e.stop_propagation().then(run),",
            "onmousedown: move |e| { let at = e.client_coordinates(); e.stop_propagation(); },",
            "onmousedown: move |_| {},",
            "onmousedown: pressed,",
        ):
            with self.subTest(body):
                self.assertEqual(self.reads(body), ["onmousedown"])

    def test_the_name_of_a_row_and_an_errors_code_are_not_keys(self):
        for body in ("rows.iter().find(|row| row.key() == key)", "had.key() != row.key()", "Err(why) => why.code() == Self::NOT_FOUND", 'row.key().to_string() == "Intro"'):
            with self.subTest(body):
                self.assertEqual(self.reads(body), [])

    def test_a_key_event_compared_with_anything_is_an_input(self):
        self.assertEqual(self.reads("onkeydown: move |e| if e.key() == wanted { run() },"), ["key() compared"])
        self.assertEqual(self.reads("let f = |e: KeyboardEvent| e.data().code() != wanted;"), ["code() compared"])
        self.assertEqual(self.reads("if pressed.key() == Key::Enter { run() }"), ["key() compared"], "a key on the other side is enough")

    def test_a_key_compared_as_text_is_an_input(self):
        event = "onkeydown: move |e| "
        for body in (
            'if e.key().to_string() == "Escape" { run() },',
            'if e.key().to_string().as_str() == "q" { run() },',
            'if e.key().to_string().eq_ignore_ascii_case("e") { run() },',
            'if e.key().to_string().to_lowercase() == "e" { run() },',
            'if matches!(e.key().to_string().as_str(), "Escape") { run() },',
            'match e.key().to_string().as_str() { "Escape" => run(), _ => {} },',
            '{ let key = e.key().to_string(); if key == "Escape" { run() } },',
        ):
            with self.subTest(body):
                self.assertEqual(len(self.reads(event + body)), 1)
        self.assertEqual(len(self.reads(event + 'match e.key().to_string().as_str() { "Enter" | "x" => run("Tab"), _ => {} },')), 2, "each key it holds it to, and not what it runs")
        self.assertEqual(self.reads('let key = row.key().to_string(); if key == "Intro" { run() }'), [])

    def test_a_test_module_presses_keys_and_is_not_counted(self):
        text = "fn a() { k == NamedKey::Enter } #[cfg(test)] mod tests { fn b() { k == NamedKey::Escape } }"
        self.assertEqual(gate.inputs_of("features/a/b/c/src/lib.rs", text), [("a", "NamedKey::Enter", 1)])

    def test_since_names_what_a_branch_adds_by_file_and_function_not_by_line(self):
        path = "features/a/src/lib.rs"
        before = {path: "fn A() { onmousedown: go, }\nfn B() { onclick: go, }"}
        self.assertEqual(gate.added(before, before, {}), [])
        self.assertEqual(gate.added({path: "\n\n" + before[path]}, before, {}), [], "it only moved")
        self.assertEqual(gate.added({"features/b/src/lib.rs": before[path]}, before, {"features/b/src/lib.rs": path}), [], "the file was renamed")
        self.assertEqual(gate.added({}, before, {}), [], "fewer is fine")
        other = {path: "fn A() { onclick: go, }\nfn B() { onmousedown: go, }"}
        self.assertEqual(gate.added(other, before, {}), [f"{path}:2: `B` reads onmousedown"], "as many in the file, but another function's")
        twice = {path: "fn A() { onmousedown: go,\nonmousedown: go, }"}
        self.assertEqual(gate.added(twice, before, {}), [f"{path}:1, 2: `A` reads onmousedown (1 more than before)"])
        hook = {path: before[path] + "\nfn C() -> Element { if a { use_drop(|| {}); } use_signal(|| 1); }"}
        self.assertEqual(gate.added(hook, before, {}), [f"{path}: `C` calls use_drop in `if`"])

    def test_the_committed_baseline_reads_back_as_itself(self):
        baseline = HERE.parent / "layout-baseline.txt"
        if baseline.exists():
            known = gate.read_baseline(baseline)
            self.assertEqual(gate.read_baseline(baseline), known)
            self.assertEqual(gate.compare(known, known), ([], []))


class Hooks(unittest.TestCase):
    def loose(self, body: str, name: str = "Panel", gives: str = " -> Element"):
        return [(hook, where) for _, hook, where in gate.loose_hooks(f"fn {name}(){gives} {{ {body} }}")]

    def test_a_hook_in_the_body_is_fine_whatever_is_around_it(self):
        self.assertEqual(self.loose("let a = use_signal(|| 1); let b = use_memo(move || a() | 2); rsx! { \"{b}\" }"), [])

    def test_the_two_faults_release_20_had(self):
        nested = "let window = use_hook(|| { let w: Option<W> = try_use_context(); w });"
        self.assertEqual(self.loose(nested), [("try_use_context", "a closure")])
        sometimes = "let w = tcp.unwrap_or_else(|| width(&theme::current::use_look())); use_drop(|| {});"
        self.assertEqual(self.loose(sometimes), [("use_look", "a closure")])

    def test_a_branch_counts_when_hooks_come_after_it(self):
        self.assertEqual(self.loose("if wide { use_drop(|| {}); } use_signal(|| 1);"), [("use_drop", "`if`")])
        self.assertEqual(self.loose("use_signal(|| 1); if wide { use_drop(|| {}); }"), [])
        self.assertEqual(self.loose("for x in xs { use_drop(|| {}); } use_signal(|| 1);"), [("use_drop", "`for`")])

    def test_a_hook_made_of_hooks_is_held_to_it_to_its_end(self):
        self.assertEqual(self.loose("match a { None => use_signal(|| 1), Some(b) => b }", "use_it", ""), [("use_signal", "`match`")])

    def test_words_strings_and_other_functions_are_not_hooks(self):
        self.assertEqual(self.loose("// if x { use_drop() }\n let s = \"{ use_drop(\"; if a { x.use_it(); } use_signal(|| s);"), [])
        self.assertEqual(gate.loose_hooks("fn plain() { if a { use_it(); } use_it(); }"), [])


class FollowedBranches(unittest.TestCase):
    """A git dependency that follows a branch needs a comment that says why."""

    def named(self, manifest: str, path: str = "Cargo.toml") -> list[str]:
        """The dependencies the gate names in `manifest`, read back from its problem lines."""
        lines = gate.branch_problems({path: manifest})
        self.assertEqual(sum(map(len, gate.problems("\n".join(lines)).values())), len(lines), "each line is a problem the gate counts")
        return [line.split("`")[1] for line in lines]

    def test_a_branch_with_no_comment_is_a_problem_in_every_kind_of_table(self):
        for table in ("dependencies", "dev-dependencies", "workspace.dependencies", "target.'cfg(unix)'.build-dependencies", 'patch."https://x.y/z"'):
            with self.subTest(table):
                self.assertEqual(self.named(f'[{table}]\nkit = {{ git = "https://x.y/kit", branch = "next" }}\n'), ["kit"])
        self.assertEqual(self.named('[dependencies.kit]\ngit = "https://x.y/kit"\nbranch = "next"\n'), ["kit"])

    def test_a_rev_a_tag_and_a_branch_named_in_a_comment_only_are_fine(self):
        self.assertEqual(self.named('[dependencies]\n# Kit branch next, pinned.\nkit = { git = "https://x.y/kit", rev = "abc" }\npen = { git = "https://x.y/pen", tag = "v1" }\n'), [])

    def test_a_comment_that_says_why_is_enough_on_the_line_or_just_above(self):
        kit = 'kit = { git = "https://x.y/kit", branch = "next" }'
        self.assertEqual(self.named(f"[dependencies]\n{kit} # follows the branch until 2.0 is cut\n"), [])
        self.assertEqual(self.named(f"[dependencies]\n# Follows the branch\n# until 2.0 is cut.\n{kit}\n"), [])
        self.assertEqual(self.named('[dependencies]\n# The branch is ours alone.\n[dependencies.kit]\ngit = "https://x.y/kit"\nbranch = "next"\n'), [])

    def test_a_comment_about_something_else_is_not_enough(self):
        kit = 'kit = { git = "https://x.y/kit", branch = "next" }'
        self.assertEqual(self.named(f"[dependencies]\n# The widgets.\n{kit}\n"), ["kit"])
        self.assertEqual(self.named(f"[dependencies]\n# Why this branch.\n\n{kit}\n"), ["kit"], "a blank line ends a comment")
        self.assertEqual(self.named(f'[dependencies]\n# Why this branch.\npen = "1"\n{kit}\n'), ["kit"], "it was about the line under it")
        self.assertEqual(self.named('[dependencies]\nkit = { git = "https://x.y/kit#branch", branch = "next" }\n'), ["kit"], "a # in a string is no comment")

    def test_one_comment_above_covers_its_run_and_one_on_a_line_only_that_line(self):
        def dep(name: str, comment: str = "") -> str:
            return f'{name} = {{ git = "https://x.y/kit", branch = "next" }}{comment}\n'

        self.assertEqual(self.named("[dependencies]\n# One branch for all three.\n" + dep("a") + dep("b") + dep("c")), [])
        self.assertEqual(self.named("[dependencies]\n" + dep("a", " # this branch, because") + dep("b")), ["b"])

    def test_a_comment_in_one_table_does_not_cover_the_same_dependency_in_another(self):
        kit = 'kit = { git = "https://x.y/kit", branch = "next" }'
        why = " # this branch until 2.0 is cut"
        unix, windows = "[target.'cfg(unix)'.dependencies]\n", "[target.'cfg(windows)'.dependencies]\n"
        self.assertEqual(self.named(f"{unix}{kit}{why}\n\n{windows}{kit}\n"), ["kit"])
        self.assertEqual(self.named(f"{unix}{kit}\n\n{windows}{kit}{why}\n"), ["kit"])
        self.assertEqual(self.named(f"{unix}{kit}{why}\n\n{windows}{kit}{why}\n"), [])
        self.assertEqual(self.named(f"[dependencies]\n{kit}{why}\n[dev-dependencies]\n{kit}\n[build-dependencies]\n{kit}\n"), ["kit", "kit"])
        own_table = 'git = "https://x.y/kit"\nbranch = "next"'
        self.assertEqual(self.named(f"[dependencies.kit]\n{own_table}{why}\n[dev-dependencies.kit]\n{own_table}\n"), ["kit"])

    def test_dotted_keys_are_read_too(self):
        dotted = '[dependencies]\nkit.git = "https://x.y/kit"\nkit.branch = "next"'
        self.assertEqual(self.named(dotted + "\n"), ["kit"])
        self.assertEqual(self.named(dotted + " # this branch until 2.0 is cut\n"), [])

    def test_trials_and_other_peoples_crates_are_left_alone(self):
        manifest = '[dependencies]\nkit = { git = "https://x.y/kit", branch = "next" }\n'
        for path in ("spikes/a/Cargo.toml", "vendor/b/Cargo.toml"):
            self.assertEqual(self.named(manifest, path), [])
        self.assertEqual(self.named(manifest, "features/a/b/c/Cargo.toml"), ["kit"])

    def test_the_tree_follows_no_branch_the_baseline_does_not_know(self):
        now = gate.problems("\n".join(gate.branch_problems(gate.tracked_manifests(gate.tracked_files()))))
        worse, _ = gate.compare(now, gate.read_baseline(gate.BASELINE))
        self.assertEqual(worse, [])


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

    def test_a_known_failure_may_name_the_one_platform_it_fails_on(self):
        import tempfile

        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "known.txt"
            path.write_text("# a comment\neverywhere::t\nmacos: only_mac::t  # FabFilter has no licence here\nlinux: only_linux::t\n")
            self.assertEqual(tests.read_known(path, "darwin"), {"everywhere::t", "only_mac::t"})
            self.assertEqual(tests.read_known(path, "linux"), {"everywhere::t", "only_linux::t"})

    def test_a_test_that_skipped_itself_is_named_from_what_the_run_said(self):
        log = (
            "     Running unittests src/lib.rs (target/debug/deps/midi_ports-1)\n"
            "skipped: tests::system::a_note: no ALSA sequencer here (/dev/snd/seq: No such file)\n"
            "test tests::system::a_note ... ok\n"
            "test tests::ports::fine ... skipped: tests::system::an_id: no ALSA sequencer here (denied)\n"
            "ok\n"
            "skipped: no recital library here\n"
        )
        code, report = self.judge(log, set(), code=0)
        self.assertEqual(code, 0)
        text = "\n".join(report)
        self.assertIn("midi_ports::tests::system::a_note: no ALSA sequencer here (/dev/snd/seq: No such file)", text)
        self.assertIn("midi_ports::tests::system::an_id: no ALSA sequencer here (denied)", text)
        self.assertNotIn("skipped", "\n".join(self.judge("test a ... ok\n", set(), code=0)[1]))

    def test_the_failures_are_written_with_cargos_own_way_to_run_them_again(self):
        verdict = tests.Verdict()
        verdict.feed(LOG.splitlines())
        data = tests.failures_for_rerun(verdict, {"studio_mcp::tests::known_bad"})
        self.assertEqual([f["name"] for f in data["unknown"]], ["studio_mcp::tests::new_bad"])
        self.assertEqual(data["crashed"], ["lighting"])
        self.assertEqual(data["compile_errors"], 0)
        failing_with_hint = (
            "     Running tests/relay.rs (target/debug/deps/devices-1)\n"
            "test relay::reaches ... FAILED\n"
            "error: test failed, to rerun pass `-p studio-engine --test devices`\n"
        )
        verdict = tests.Verdict()
        verdict.feed(failing_with_hint.splitlines())
        self.assertEqual(tests.failures_for_rerun(verdict, set())["unknown"], [{"name": "devices::relay::reaches", "rerun": "-p studio-engine --test devices"}])


HANG = (
    "     Running tests/hang.rs (target/debug/deps/editing-1)\n"
    "test fine ... ok\n"
    "test waits::forever has been running for over 60 seconds\n"
    "test also::slow has been running for over 60 seconds\n"
    "test also::slow ... ok\n"
    "ci-tests: TIMED OUT editing after 600s (killed; the limit is 600s a binary)\n"
    "error: test failed, to rerun pass `-p editing --test hang`\n"
)


class Timeout(unittest.TestCase):
    def test_a_killed_binary_is_red_and_the_test_that_never_finished_is_named(self):
        verdict = tests.Verdict()
        verdict.feed(HANG.splitlines())
        code, report = tests.judge(verdict, set(), 1)
        text = "\n".join(report)
        self.assertEqual(code, 1)
        self.assertIn("editing: killed after 600s", text)
        self.assertIn("still running when killed: waits::forever", text)
        self.assertNotIn("also::slow", text)  # it finished
        self.assertNotIn("failed without naming a test", text)  # said once, as a hang

    def test_a_hang_is_never_something_to_run_again_on_the_base(self):
        verdict = tests.Verdict()
        verdict.feed(HANG.splitlines())
        data = tests.failures_for_rerun(verdict, set())
        self.assertEqual(data["timed_out"], ["editing"])
        self.assertEqual(data["crashed"], [])

    def watched(self, script: str, timeout: float):
        return tests.run_watched(["sh", "-c", script], HERE, timeout, poll=0.1)

    def test_a_binary_that_runs_past_the_limit_is_killed_and_the_run_goes_on(self):
        script = (
            "echo '     Running tests/hang.rs (target/debug/deps/editing-1)'; "
            "sleep 30 & wait; "
            "echo '     Running unittests src/lib.rs (target/debug/deps/next-2)'; "
            "echo 'test result: ok. 1 passed; 0 failed; 0 ignored'"
        )
        started = tests.time.monotonic()
        _, lines = self.watched(script, 1)
        self.assertLess(tests.time.monotonic() - started, 20)
        self.assertTrue(any(l.startswith("ci-tests: TIMED OUT editing after") for l in lines), lines)
        self.assertIn("test result: ok. 1 passed; 0 failed; 0 ignored", lines)
        verdict = tests.Verdict()
        verdict.feed(lines)
        self.assertEqual([b for b, _ in verdict.timed_out], ["editing"])

    def test_a_binary_that_finishes_in_time_is_left_alone(self):
        script = "echo '     Running tests/ok.rs (target/debug/deps/quick-1)'; sleep 1; echo 'test result: ok. 1 passed; 0 failed; 0 ignored'"
        code, lines = self.watched(script, 30)
        self.assertEqual(code, 0)
        self.assertFalse(any("TIMED OUT" in l for l in lines))

    def test_the_clock_stops_between_binaries(self):
        # Compiling or linking between two binaries is not a hang of the first.
        script = "echo '     Running tests/ok.rs (target/debug/deps/quick-1)'; echo 'test result: ok. 1 passed; 0 failed; 0 ignored'; sleep 2"
        _, lines = self.watched(script, 1)
        self.assertFalse(any("TIMED OUT" in l for l in lines))


class DocTests(unittest.TestCase):
    """`--workspace` runs rustdoc only on the packages whose sources could hold a doc-test."""

    def package(self, root: Path, name: str, source: str, doctest: bool = True) -> dict:
        (root / name / "src").mkdir(parents=True)
        (root / name / "src" / "lib.rs").write_text(source)
        target = {"kind": ["lib"], "src_path": str(root / name / "src" / "lib.rs"), "doctest": doctest}
        return {"name": name, "targets": [target, {"kind": ["test"], "src_path": str(root / name / "tests" / "x.rs")}]}

    def test_a_package_with_a_doc_block_or_a_readme_is_tested_and_one_without_is_not(self):
        import tempfile

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            metadata = {
                "packages": [
                    self.package(root, "fenced", "/// ```\n/// assert!(true);\n/// ```\npub fn f() {}\n"),
                    self.package(root, "inner", "//! ```\n//! let _ = 1;\n//! ```\n"),
                    self.package(root, "readme", '#![doc = include_str!("../README.md")]\n'),
                    self.package(root, "plain", "/// No example here.\npub fn f() {}\n// ``` in a plain comment\n"),
                    self.package(root, "off", "/// ```\n/// x\n/// ```\n", doctest=False),
                    {"name": "binary", "targets": [{"kind": ["bin"], "src_path": str(root / "binary.rs")}]},
                ]
            }
            self.assertEqual(tests.doc_test_packages(metadata), ["fenced", "inner", "readme"])

    def test_a_block_in_a_module_file_counts(self):
        import tempfile

        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            package = self.package(root, "nested", "mod deep;\n")
            (root / "nested" / "src" / "deep.rs").write_text("    /// ```\n    /// 1;\n    /// ```\n")
            self.assertEqual(tests.doc_test_packages({"packages": [package]}), ["nested"])


if __name__ == "__main__":
    unittest.main()
