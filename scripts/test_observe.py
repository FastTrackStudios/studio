"""scripts/observe: the query it sends, and that the password only ever goes to
curl on stdin. A fake `curl` on PATH records its arguments and stdin; nothing
touches the network."""

import json
import os
import shutil
import stat
import subprocess
import tempfile
import time
import unittest

SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "observe")
PASSWORD = "dummy-pw-with-\"quote\"-and-\\slash"

FAKE_CURL = """#!/bin/sh
printf '%s\\n' "$@" > "$REC/argv"
cat > "$REC/stdin"
cat "$REC/response"
"""


@unittest.skipUnless(shutil.which("jq") and shutil.which("bash"), "needs jq and bash")
class ObserveTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="observe-test-")
        self.addCleanup(shutil.rmtree, self.dir)
        bin_dir = os.path.join(self.dir, "bin")
        os.mkdir(bin_dir)
        curl = os.path.join(bin_dir, "curl")
        with open(curl, "w") as f:
            f.write(FAKE_CURL)
        os.chmod(curl, 0o755)
        self.pwfile = os.path.join(self.dir, "pw")
        with open(self.pwfile, "w") as f:
            f.write(PASSWORD + "\n")
        os.chmod(self.pwfile, 0o600)
        with open(os.path.join(self.dir, "response"), "w") as f:
            json.dump({"hits": [{"service_name": "signal", "operation_name": "crash"}, {"n": 2}]}, f)
        self.env = {
            "PATH": bin_dir + os.pathsep + os.environ["PATH"],
            "HOME": self.dir,
            "REC": self.dir,
            "FTS_OBSERVE_PASSWORD_FILE": self.pwfile,
        }

    def run_observe(self, *args):
        return subprocess.run(["bash", SCRIPT, *args], env=self.env, capture_output=True, text=True)

    def recorded(self, name):
        with open(os.path.join(self.dir, name)) as f:
            return f.read()

    def test_crashes_asks_for_the_apps_crash_spans_and_prints_the_hits(self):
        before = time.time()
        done = self.run_observe("crashes", "--app", "signal", "--machine", "voyager")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual([json.loads(line) for line in done.stdout.splitlines()], [{"service_name": "signal", "operation_name": "crash"}, {"n": 2}])
        argv = self.recorded("argv").splitlines()
        self.assertIn("https://observe.fasttrackstudio.app/api/default/_search?type=traces", argv)
        body = json.loads(argv[argv.index("--data-binary") + 1])["query"]
        self.assertIn("operation_name = 'crash'", body["sql"])
        self.assertIn("crash_app = 'signal'", body["sql"])
        self.assertIn("fts_machine = 'voyager'", body["sql"])
        self.assertEqual(body["size"], 5, "the last few")
        month = 30 * 86400 * 1_000_000
        self.assertAlmostEqual(body["end_time"] - body["start_time"], month + 60 * 1_000_000, delta=5_000_000, msg="a month back by default")
        self.assertGreaterEqual(body["start_time"], (before - 30 * 86400 - 5) * 1_000_000)

    def test_the_password_goes_to_curl_on_stdin_only(self):
        self.assertEqual(self.run_observe("errors", "--app", "ignition", "--since", "1h").returncode, 0)
        argv = self.recorded("argv")
        self.assertNotIn("dummy-pw", argv, "never an argument")
        self.assertIn("-K", argv.splitlines())
        stdin = self.recorded("stdin")
        self.assertEqual(stdin, 'user = "agent@fasttrackstudio.app:dummy-pw-with-\\"quote\\"-and-\\\\slash"\n', "a curl config, quotes and backslashes escaped")
        sql = json.loads(self.recorded("argv").splitlines()[self.recorded("argv").splitlines().index("--data-binary") + 1])["query"]["sql"]
        self.assertIn("span_status = 'ERROR'", sql)
        self.assertIn("service_name = 'ignition'", sql)

    def test_a_password_file_others_can_read_is_not_read(self):
        os.chmod(self.pwfile, 0o644)
        done = self.run_observe("crashes")
        self.assertEqual(done.returncode, 2)
        self.assertIn("not 0600", done.stderr)
        self.assertNotIn("dummy-pw", done.stdout + done.stderr)
        self.assertFalse(os.path.exists(os.path.join(self.dir, "argv")), "curl never ran")

    def test_no_file_says_where_it_should_be(self):
        self.env["FTS_OBSERVE_PASSWORD_FILE"] = os.path.join(self.dir, "missing")
        done = self.run_observe("crashes")
        self.assertEqual(done.returncode, 2)
        self.assertIn("no password file", done.stderr)

    def test_names_that_go_into_the_query_are_plain_words(self):
        for args in (["crashes", "--app", "x' or 1=1 --"], ["errors", "--machine", "a b"], ["crashes", "--since", "7 days"], ["sql"], ["nonsense"]):
            done = self.run_observe(*args)
            self.assertEqual(done.returncode, 2, args)
            self.assertFalse(os.path.exists(os.path.join(self.dir, "argv")), f"curl ran for {args}")

    def test_the_script_is_executable_in_the_repo(self):
        self.assertTrue(os.stat(SCRIPT).st_mode & stat.S_IXUSR, "chmod +x scripts/observe")


if __name__ == "__main__":
    unittest.main()
