#!/usr/bin/env python3
"""Two programs edit one chart through a real Drive node, which is stopped and
started again under them. The node is a throwaway: its own port, a temporary
folder, no sign-in, no iroh.

  cargo build -p keyflow-live-assembly --example together
  python3 apps/keyflow/live-assembly/examples/together.py [drive-node]
"""
import os, queue, re, signal, socket, subprocess, sys, tempfile, threading, time

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "../../../.."))
TOGETHER = os.path.join(ROOT, "target/debug/examples/together")
NODE = sys.argv[1] if len(sys.argv) > 1 else "drive-node"
QUIET = dict(os.environ, OTEL_SDK_DISABLED="true", DO_NOT_TRACK="1")


class Device:
    def __init__(self, number, url, song, folder):
        own = os.path.join(folder, f"device-{number}")
        os.makedirs(own)
        self.program = subprocess.Popen(
            [TOGETHER, url, song, str(number), own],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=QUIET,
        )
        self.said = queue.Queue()
        threading.Thread(target=lambda: [self.said.put(line.strip()) for line in self.program.stdout], daemon=True).start()

    def ask(self, line):
        self.program.stdin.write(line + "\n")
        self.program.stdin.flush()
        return self.said.get(timeout=10)

    def now(self):
        here, online, keeps, chart = re.match(r"here (\d+) online (\w+) keeps (\w+) chart (.*)", self.ask("say")).groups()
        return {"here": int(here), "online": online == "true", "keeps": keeps == "true", "chart": chart}


def until(what, true, limit=25.0):
    began = time.monotonic()
    while not true():
        if time.monotonic() - began > limit:
            raise SystemExit(f"NOT WITHIN {limit} s: {what}")
        time.sleep(0.02)
    print(f"ok  {what} ({(time.monotonic() - began) * 1000:.0f} ms)", flush=True)


def main():
    with socket.socket() as free:
        free.bind(("127.0.0.1", 0))
        port = free.getsockname()[1]
    programs = []
    with tempfile.TemporaryDirectory(prefix="keyflow-together-") as folder:
        song = os.path.join(folder, "Together.session")
        subprocess.run([TOGETHER, "new", song], check=True)

        def node():
            log = open(os.path.join(folder, "node.log"), "a")
            started = subprocess.Popen(
                [NODE, "--listen", f"127.0.0.1:{port}", "--data", os.path.join(folder, "node"), "--org", "test", "--no-iroh"],
                stdout=log, stderr=log, env=QUIET, start_new_session=True,
            )
            programs.append(started)
            return started

        def stop(program):
            program.send_signal(signal.SIGTERM)
            program.wait(timeout=10)

        try:
            running = node()
            url = f"ws://127.0.0.1:{port}/sync"
            one, two = Device(1, url, song, folder), Device(2, url, song, folder)
            programs += [one.program, two.program]
            both = lambda: (one.now(), two.now())
            same = lambda *chords: (lambda a, b: a["chart"] == b["chart"] and all(c in a["chart"] for c in chords))(*both())
            until("each sees the other", lambda: all(d["here"] == 2 for d in both()))
            until("one of them writes the file", lambda: sum(d["keeps"] for d in both()) == 1)
            one.ask("chord 1 Am")
            until("an edit reaches the other", lambda: "Am" in two.now()["chart"])
            one.ask("bars 2 Dm Gm")
            two.ask("chord 4 Em")
            until("two edits in one section at once are both there", lambda: same("Am", "Dm", "Gm", "Em"))
            two.ask("undo")
            until("an undo takes back one's own edit alone", lambda: same("Am", "Dm", "Gm") and "Em" not in one.now()["chart"])
            stop(running)
            until("the node gone, both say so", lambda: not any(d["online"] for d in both()))
            one.ask("chord 1 Bb")
            two.ask("bars 8 Fm")
            assert one.now()["chart"] != two.now()["chart"], "apart meanwhile"
            running = node()
            until("the node back, what each did apart is joined", lambda: same("Bb", "Dm", "Gm", "Fm"))
            until("one of them writes the file still", lambda: sum(d["keeps"] for d in both()) == 1)
            writer, other = (one, two) if one.now()["keeps"] else (two, one)
            writer.program.kill()
            until("the writer killed, the other writes", lambda: other.now()["keeps"] and other.now()["here"] == 1)
            print("chart", other.now()["chart"])
        except BaseException:
            print(open(os.path.join(folder, "node.log")).read()[-1500:], file=sys.stderr)
            raise
        finally:
            for program in programs:
                if program.poll() is None:
                    program.kill()
                    program.wait()


main()
