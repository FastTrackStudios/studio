#!/usr/bin/env python3
"""Drive the old engine (FastTrackStudios/studio at 6985ad98f) headless,
the way its own fixture tests do (tests/unbreakable/engine.rs), to make
reference renders and capture its program-facing lists.

Standard library only. Subcommands:

  render   --bin B --sources S --media M --out O --work W --run N
           [--full] [--home sandbox|user] [session ...]
  lists    --bin B --out O [--studio-mcp P] [--seeds FILE]
  manifest --renders R [--against RUN ...] --out MANIFEST.tsv
           [--work W --inputs INPUTS.tsv]
  stats    FILE.wav ...
  compare  A.wav B.wav

reference/6985ad98f/README.md says how each was used.

`render` makes O/<run>/<session>.wav and O/<run>/<session>.json (the
MIX_RENDER answer). Every engine is started fresh, in a private sandbox
under /tmp, on the null audio device, with its MCP door on a free
loopback port and telemetry export off, and is stopped on its control
socket (killed if it does not go) before the next one starts.
"""

import argparse
import json
import math
import os
import re
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

# The reference projects. `song` is the file opened; `to` is MIX_RENDER's
# end when the default (the end of the last item) does not exist
# (markers-only has no items, so it ends at its last region). `stage` is
# the fixture folder when it isn't the name. `arrangement` is made over
# MCP after the open, as the old fixture test makes it
# (tests/fixtures/check.rs `arrangements`), and the render is of it.
# `extra` sessions render only when named.
SESSIONS = {
    "arrangements": {"song": "arrangements.RPP"},
    "chart-repeats": {"song": "chart-repeats.RPP"},
    "drum-kit": {"song": "drum-kit.RPP"},
    "markers-only": {"song": "markers-only.RPP", "to": "Bridge end"},
    "multitrack-click": {"song": "multitrack-click.RPP"},
    "same-name": {"song": "same-name.RPP"},
    "Waltz": {"song": "Waltz.RPP"},
    "arrangements-big-chorus": {
        "song": "arrangements.RPP",
        "stage": "arrangements",
        "extra": True,
        # fixture.toml's [[arrangement]]: SECTION_INSERT's arguments.
        "arrangement": {
            "name": "Big Chorus",
            "insert": {"kind": "chorus", "from": "Verse 1", "to": "Verse 1 end"},
        },
    },
}

# Environment the old harness removes before starting an engine
# (tests/unbreakable/engine.rs), so nothing of the owner's leaks in.
SCRUB = [
    "OTEL_EXPORTER_OTLP_ENDPOINT",
    "OTEL_EXPORTER_OTLP_TRACES_ENDPOINT",
    "OTEL_EXPORTER_OTLP_METRICS_ENDPOINT",
    "OTEL_EXPORTER_OTLP_LOGS_ENDPOINT",
    "OTEL_EXPORTER_OTLP_HEADERS",
    "OTEL_EXPORTER_OTLP_PROTOCOL",
    "FTS_MCP_TOKEN",
    "FTS_MCP",
    "FTS_DAW_OPEN",
    "FTS_ENGINE_SILENT",
    "STUDIO_ENGINE",
    "STUDIO_EXT_DEV",
    "FTS_ENGINES_DIR",
    "STUDIO_MCP_SOCKET",
    "FTS_CONTROL_DIR",
]

START_WAIT = 90.0
OPEN_WAIT = 300.0
STOP_WAIT = 20.0


def log(*a):
    print(*a, file=sys.stderr, flush=True)


def free_port():
    s = socket.socket()
    s.bind(("0.0.0.0", 0))
    port = s.getsockname()[1]
    s.close()
    return port


class Engine:
    """One private `daw-extension --engine`."""

    def __init__(self, bin_path, label, home=None, extra_env=None):
        self.sandbox = Path(tempfile.mkdtemp(prefix="refold-", dir="/tmp"))
        root = self.sandbox
        self.dirs = {k: root / k for k in ("run", "data", "engine", "engines", "cache", "config", "home")}
        for d in self.dirs.values():
            d.mkdir(parents=True)
        env = {k: v for k, v in os.environ.items() if k not in SCRUB}
        env.update(
            {
                "FTS_DAW_ENGINE_DIR": str(self.dirs["engine"]),
                "XDG_RUNTIME_DIR": str(self.dirs["run"]),
                "XDG_DATA_HOME": str(self.dirs["data"]),
                "XDG_CACHE_HOME": str(self.dirs["cache"]),
                "FTS_ENGINES_DIR": str(self.dirs["engines"]),
                "STUDIO_INSTANCE": f"reference-{label}-{os.getpid()}",
                "FTS_MCP_PORT": "0",
                "FTS_MCP_PRIVATE": "1",
                "FTS_AUDIO_DEVICE": "null",
                "FTS_RENDER_WORKER": "process",
                "FTS_DAW_LEAD_PORT": str(free_port()),
                "OTEL_SDK_DISABLED": "true",
            }
        )
        if home == "sandbox":
            # Nothing of this machine's: no ~/.config/fts guide samples,
            # no ~/.config/signal, no ~/.clap.
            env["HOME"] = str(self.dirs["home"])
            env["XDG_CONFIG_HOME"] = str(self.dirs["config"])
        env.update(extra_env or {})
        self.log_path = root / "engine.out"
        out = open(self.log_path, "wb")
        self.proc = subprocess.Popen(
            [str(bin_path), "--engine"],
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=out,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        self.pid = self.proc.pid
        log(f"engine {label}: pid {self.pid}, sandbox {root}")
        self.url = self._wait_door()

    def _wait_door(self):
        reg = self.dirs["engines"] / f"studio-{self.pid}.json"
        began = time.monotonic()
        while True:
            if self.proc.poll() is not None:
                raise RuntimeError(f"the engine exited ({self.proc.returncode}):\n{self.tail()}")
            try:
                url = json.loads(reg.read_text())["mcp"]
                if ":0/" not in url:
                    rpc(url, "ping", {})
                    return url
            except Exception:
                pass
            if time.monotonic() - began > START_WAIT:
                raise RuntimeError(f"no MCP door in {START_WAIT}s:\n{self.tail()}")
            time.sleep(0.1)

    def tail(self, n=40):
        try:
            return "\n".join(self.log_path.read_text(errors="replace").splitlines()[-n:])
        except OSError:
            return ""

    def run(self, action, args):
        return run(self.url, action, args)

    def stop(self):
        if self.proc.poll() is None:
            try:
                s = socket.socket(socket.AF_UNIX)
                s.settimeout(5)
                s.connect(str(self.dirs["engine"] / "control.sock"))
                s.sendall(b'{"stop":true}\n')
                s.recv(4096)
                s.close()
            except OSError as e:
                log(f"engine {self.pid}: control socket: {e}")
            began = time.monotonic()
            while self.proc.poll() is None and time.monotonic() - began < STOP_WAIT:
                time.sleep(0.1)
            if self.proc.poll() is None:
                log(f"engine {self.pid}: did not stop, killing it")
                self.proc.kill()
                self.proc.wait()
        log(f"engine {self.pid}: stopped ({self.proc.returncode})")

    def cleanup(self, keep_log_to=None):
        if keep_log_to:
            shutil.copy(self.log_path, keep_log_to)
        shutil.rmtree(self.sandbox, ignore_errors=True)


def rpc(url, method, params, timeout=1800):
    body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).encode()
    req = urllib.request.Request(
        url,
        data=body,
        headers={"content-type": "application/json", "accept": "application/json"},
    )
    with urllib.request.urlopen(req, timeout=timeout) as r:
        answer = json.loads(r.read())
    if "error" in answer:
        raise RuntimeError(f"{method}: {answer['error']}")
    return answer["result"]


def run(url, action, args):
    """The engine's `run` tool, as its harness calls it (tests/unbreakable/mcp.rs)."""
    result = rpc(url, "tools/call", {"name": "run", "arguments": {"id": action, "args": args}})
    text = (result.get("content") or [{}])[0].get("text", "")
    if result.get("isError"):
        raise RuntimeError(f"{action}: {text}")
    if "structuredContent" in result:
        return result["structuredContent"]
    try:
        return json.loads(text)
    except ValueError:
        return text


def opened(engine):
    """Wait for SESSION_OPEN to finish (tests/fixtures/check.rs `opened`)."""
    began = time.monotonic()
    while True:
        o = engine.run("SESSION_OPENING", {})
        state = o.get("state") if isinstance(o, dict) else None
        if state == "failed":
            raise RuntimeError(f"the open failed: {o}")
        if state == "idle":
            rows = engine.run("SESSION_SONGS", {})
            if rows and all(r.get("state") == "open" for r in rows):
                return rows
        if time.monotonic() - began > OPEN_WAIT:
            raise RuntimeError(f"not open after {OPEN_WAIT}s: {o}")
        time.sleep(0.1)


def stage(name, sources, media, into, drop=()):
    """A fresh copy of `name`: its committed files from `sources`, its
    generated WAVs from `media` (the old fixture test's run folders)."""
    folder = SESSIONS[name].get("stage", name)
    if folder == "Waltz":
        src = sources / "new" / "from-rpp"
        gen = media / "new-rpp" / "Waltz"
    else:
        src = sources / "sessions" / folder
        gen = media / folder / "sessions" / folder
    if into.exists():
        shutil.rmtree(into)
    into.mkdir(parents=True)
    for f in src.iterdir():
        if f.is_file() and not f.name.endswith(tuple(drop)):
            shutil.copy(f, into / f.name)
    for wav in sorted(gen.rglob("*.wav")):
        rel = wav.relative_to(gen)
        if rel.parts[0] in ("Renders", "Peaks", "Proxies"):
            continue
        (into / rel).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(wav, into / rel)
    return into / SESSIONS[name]["song"]


def cmd_render(a):
    out = Path(a.out) / a.run
    out.mkdir(parents=True, exist_ok=True)
    work = Path(a.work) / a.run
    names = a.sessions or [n for n, s in SESSIONS.items() if not s.get("extra")]
    extra_env = dict(kv.split("=", 1) for kv in a.env)
    failed = []
    for name in names:
        song = stage(name, Path(a.sources), Path(a.media), work / name, a.drop)
        wav = out / f"{name}.wav"
        if wav.exists():
            wav.unlink()
        engine = None
        try:
            engine = Engine(a.bin, f"{a.run}-{name}", a.home, extra_env)
            t0 = time.monotonic()
            engine.run("SESSION_OPEN", {"path": str(song)})
            rows = opened(engine)
            open_s = time.monotonic() - t0
            steps = [["SESSION_OPEN", {"path": f"<staged>/{name}/{SESSIONS[name]['song']}"}]]
            arrangement = SESSIONS[name].get("arrangement")
            if arrangement:
                # As tests/fixtures/check.rs `arrangements` makes it: a
                # checkpoint names the branch, the branch is opened, the
                # section inserted, the branch saved; it stays open.
                branch = song.with_suffix(".session") / arrangement["name"]
                for action, args, shown in [
                    ("SESSION_CHECKPOINT", {"name": arrangement["name"]}, None),
                    ("SESSION_OPEN", {"path": str(branch)}, {"path": f"<staged>/{name}/{song.stem}.session/{arrangement['name']}"}),
                    ("SECTION_INSERT", arrangement["insert"], None),
                    ("SESSION_SAVE", {}, None),
                ]:
                    engine.run(action, args)
                    if action == "SESSION_OPEN":
                        rows = opened(engine)
                    steps.append([action, shown or args])
            # `--then ACTION=JSON`: actions run after opening, in order,
            # before the render (the prepared set mutes the guide this way);
            # each is a step, and its answer is kept.
            then = []
            for spec in a.then:
                action, _, text = spec.partition("=")
                args_then = json.loads(text or "{}")
                # `?ACTION`: a read whose failure is kept, not fatal.
                if action.startswith("?"):
                    action = action[1:]
                    try:
                        answer = engine.run(action, args_then)
                    except Exception as e:  # noqa: BLE001 - kept in the record
                        answer = {"failed": str(e)}
                    then.append({"action": action, "args": args_then, "answer": answer})
                    continue
                then.append({"action": action, "args": args_then, "answer": engine.run(action, args_then)})
                steps.append([action, args_then])
            tracks = engine.run("SESSION_TRACKS", {})
            sections = engine.run("SESSION_SECTIONS", {})
            args = {"to_file": str(wav)}
            if "to" in SESSIONS[name]:
                args["to"] = SESSIONS[name]["to"]
            if a.full:
                args["full"] = True
            t1 = time.monotonic()
            answer = engine.run("MIX_RENDER", args)
            record = {
                "env": extra_env,
                "dropped": a.drop,
                "steps": steps,
                "then": then,
                "tracks": tracks,
                "sections": sections,
                "session": name,
                "song": str(song),
                "args": args,
                "open_s": round(open_s, 3),
                "render_s": round(time.monotonic() - t1, 3),
                "songs": rows,
                "answer": answer,
            }
            (out / f"{name}.json").write_text(json.dumps(record, indent=2, sort_keys=True) + "\n")
            log(f"{name}: rendered {wav}")
        except Exception as e:
            failed.append(name)
            log(f"{name}: FAILED: {e}")
            if engine:
                log(engine.tail(30))
        finally:
            if engine:
                engine.stop()
                engine.cleanup(keep_log_to=out / f"{name}.engine.log")
    if failed:
        log(f"failed: {failed}")
        return 1
    return 0


def read_wav(path):
    """(rate, channels, bits, format tag, frames, interleaved samples as floats or ints)."""
    data = Path(path).read_bytes()
    if data[:4] != b"RIFF" or data[8:12] != b"WAVE":
        raise ValueError(f"{path}: not a WAVE file")
    pos, fmt, samples = 12, None, None
    while pos + 8 <= len(data):
        cid, size = data[pos : pos + 4], struct.unpack_from("<I", data, pos + 4)[0]
        body = data[pos + 8 : pos + 8 + size]
        if cid == b"fmt ":
            tag, ch, rate, _, _, bits = struct.unpack_from("<HHIIHH", body)
            if tag == 0xFFFE:
                tag = struct.unpack_from("<H", body, 24)[0]
            fmt = (rate, ch, bits, tag)
        elif cid == b"data":
            samples = body
        pos += 8 + size + (size & 1)
    rate, ch, bits, tag = fmt
    if tag == 3 and bits == 32:
        vals = struct.unpack(f"<{len(samples) // 4}f", samples)
    elif tag == 1 and bits == 16:
        vals = [v / 32768 for v in struct.unpack(f"<{len(samples) // 2}h", samples)]
    else:
        raise ValueError(f"{path}: format {tag}/{bits} not read here")
    return rate, ch, bits, tag, len(vals) // ch, vals, samples


def cmd_stats(a):
    for f in a.files:
        rate, ch, bits, tag, frames, vals, _ = read_wav(f)
        peak = max((abs(v) for v in vals), default=0.0)
        nonfinite = sum(1 for v in vals if not math.isfinite(v))
        print(
            json.dumps(
                {
                    "file": f,
                    "rate": rate,
                    "channels": ch,
                    "bits": bits,
                    "float": tag == 3,
                    "frames": frames,
                    "peak": peak,
                    "peak_dbfs": round(20 * math.log10(peak), 4) if peak > 0 else None,
                    "nonfinite": nonfinite,
                }
            )
        )
    return 0


def cmd_compare(a):
    ra = read_wav(a.a)
    rb = read_wav(a.b)
    same_bytes = ra[6] == rb[6] and ra[:5] == rb[:5]
    n = min(len(ra[5]), len(rb[5]))
    diff = max((abs(x - y) for x, y in zip(ra[5][:n], rb[5][:n])), default=0.0)
    print(
        json.dumps(
            {
                "a": a.a,
                "b": a.b,
                "identical_samples": same_bytes,
                "frames": [ra[4], rb[4]],
                "max_abs_diff": diff,
                "max_abs_diff_dbfs": round(20 * math.log10(diff), 2) if diff > 0 else None,
            }
        )
    )
    return 0 if same_bytes else 3


def sort_tools(tools):
    return sorted(tools, key=lambda t: t.get("name", ""))


def studio_mcp_session(path, env, requests):
    """Talk to studio-mcp over stdio: one JSON-RPC line out, one in."""
    p = subprocess.Popen(
        [str(path)],
        env=env,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
    )
    answers = []
    try:
        for i, (method, params) in enumerate(requests, start=1):
            msg = {"jsonrpc": "2.0", "method": method, "params": params}
            if not method.startswith("notifications/"):
                msg["id"] = i
            p.stdin.write(json.dumps(msg) + "\n")
            p.stdin.flush()
            if "id" not in msg:
                continue
            while True:
                line = p.stdout.readline()
                if not line:
                    raise RuntimeError("studio-mcp closed its output")
                got = json.loads(line)
                if got.get("id") == i:
                    answers.append(got)
                    break
    finally:
        p.stdin.close()
        try:
            p.wait(timeout=10)
        except subprocess.TimeoutExpired:
            p.kill()
            p.wait()
    return answers


# What an action's listing says that depends on the state the engine is
# in (no song open here), not on what the action is: left out of the
# golden list so it compares across runs.
VOLATILE = ("enabled", "checked", "disabled_reason")

# The architect MCP door cuts one answer at 100,000 bytes, and the whole
# action list is more than that, so it is asked for in pieces.
CUT_MARK = "[cut at "
# An action id: upper case, digits and underscores (`LISTEN`, `TRACK_SET`).
ID = re.compile(r"\b(?=[A-Z0-9_]{3,}\b)[A-Z][A-Z0-9]*(?:_[A-Z0-9]+)*\b")


def write_json(path, value):
    Path(path).write_text(json.dumps(value, indent=2, sort_keys=True, ensure_ascii=False) + "\n")


def mcp_actions(url, args):
    """One `actions` call: (rows, None) when whole, (None, text) when cut."""
    r = rpc(url, "tools/call", {"name": "actions", "arguments": args})
    text = r["content"][0]["text"]
    if CUT_MARK in text[-200:]:
        return None, text
    listed = json.loads(text)
    if listed["count"] != len(listed["actions"]):
        raise RuntimeError(f"actions {args}: count {listed['count']} but {len(listed['actions'])} rows")
    return listed["actions"], text


def harvest(url, seeds):
    """Every action, from `actions` pieces that each fit whole.

    Each effect is asked for; an effect whose answer is cut is asked for
    again filtered by an id prefix (`TRACK_`, then `TRACK_ADD`, ...), and
    a cut prefix is split by the next part of the ids seen under it. A
    prefix is taken from every id seen anywhere (in answers, in
    descriptions, and `seeds`), until no answer names a new one. Returns
    the rows by id, the pieces asked and the effects' whole counts.
    """
    rows, pieces, counts = {}, [], {}
    seen = set(seeds)

    def ask(args):
        got, text = mcp_actions(url, args)
        pieces.append({"args": args, "whole": got is not None, "rows": None if got is None else len(got)})
        seen.update(ID.findall(text))
        if got is not None:
            for x in got:
                rows[x["id"]] = x
        return got

    cut_effects = []
    for eff in ("read-only", "mutating", "destructive"):
        got = ask({"effect": eff})
        if got is None:
            cut_effects.append(eff)
        else:
            counts[eff] = len(got)
    asked = set()
    while True:
        todo = []
        for eff in cut_effects:
            for i in sorted(seen):
                parts = i.split("_")
                for n in range(1, len(parts) + 1):
                    prefix = "_".join(parts[:n]) + ("_" if n < len(parts) else "")
                    if (eff, prefix) in asked:
                        if (eff, prefix, "whole") in asked:
                            break
                        continue
                    todo.append((eff, prefix))
                    break
        todo = sorted(set(todo))
        if not todo:
            break
        for eff, prefix in todo:
            asked.add((eff, prefix))
            if ask({"effect": eff, "filter": prefix}) is not None:
                asked.add((eff, prefix, "whole"))
    for (eff, prefix) in [k for k in asked if len(k) == 2]:
        if (eff, prefix, "whole") not in asked and not any(
            (eff, longer, "whole") in asked for (e2, longer) in [k for k in asked if len(k) == 2] if e2 == eff and longer.startswith(prefix)
        ):
            raise RuntimeError(f"{eff} {prefix!r}: still cut and not split")
    return rows, pieces, counts, cut_effects


def cmd_lists(a):
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    seeds = []
    if a.seeds:
        seeds = ID.findall(Path(a.seeds).read_text())
    engine = Engine(a.bin, "lists", "sandbox")
    try:
        # 1. The engine's MCP door: its tools.
        tools = rpc(engine.url, "tools/list", {})
        engine_tools = sort_tools(tools.get("tools", []))
        log(f"engine MCP tools: {[t['name'] for t in engine_tools]}")

        # 2. Every action, in pieces that fit.
        rows, pieces, counts, cut = harvest(engine.url, seeds)
        by_effect = {}
        for x in rows.values():
            by_effect[x["effect"]] = by_effect.get(x["effect"], 0) + 1
        for eff, n in counts.items():
            if by_effect.get(eff) != n:
                raise RuntimeError(f"{eff}: listed whole {n}, harvested {by_effect.get(eff)}")
        log(f"actions: {len(rows)} {by_effect}; {len(pieces)} pieces; cut whole: {cut}")

        # 3. Every action described (`describe`): its arguments' and its
        # answer's JSON Schemas.
        actions = []
        for i in sorted(rows):
            r = rpc(engine.url, "tools/call", {"name": "describe", "arguments": {"id": i}})
            if r.get("isError"):
                raise RuntimeError(f"describe {i}: {r['content'][0]['text']}")
            d = r.get("structuredContent") or json.loads(r["content"][0]["text"])
            actions.append({k: v for k, v in {**rows[i], **d}.items() if k not in VOLATILE})
        not_actions = sorted(set(seeds) - set(rows))
        write_json(
            out / "actions.json",
            {
                "source": "daw-extension --engine at 6985ad98f, headless, no song open: MCP `actions` in pieces (effect, then id prefix), each action merged with MCP `describe`",
                "left_out": list(VOLATILE),
                "count": len(actions),
                "by_effect": dict(sorted(by_effect.items())),
                "actions": actions,
            },
        )
        write_json(out / "actions-pieces.json", {"pieces": pieces, "seeds_not_actions_here": not_actions})

        # 4. studio-mcp's tools. It is a client of the desktop app's
        # control socket (`<runtime>/fts/studio.sock`), which the headless
        # engine does not serve, so it is asked with no app to reach.
        studio = None
        if a.studio_mcp:
            env = {k: v for k, v in os.environ.items() if k not in SCRUB}
            env["HOME"] = str(engine.dirs["home"])
            env["XDG_RUNTIME_DIR"] = str(engine.dirs["run"])
            env["STUDIO_MCP_SOCKET"] = str(engine.dirs["run"] / "fts" / "studio.sock")
            init = ("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "reference", "version": "0"}})
            answers = studio_mcp_session(a.studio_mcp, env, [init, ("notifications/initialized", {}), ("tools/list", {})])
            result = answers[0].get("result", {})
            studio = {
                "server": result.get("serverInfo"),
                "instructions": result.get("instructions"),
                "tools": sort_tools(answers[-1].get("result", {}).get("tools", [])),
            }
            log(f"studio-mcp: {len(studio['tools'])} tools")
        write_json(
            out / "mcp-tools.json",
            {
                "engine": {
                    "source": "daw-extension --engine at 6985ad98f: MCP tools/list on its HTTP door",
                    "count": len(engine_tools),
                    "tools": engine_tools,
                },
                "studio-mcp": None
                if studio is None
                else {
                    "source": "studio-mcp at 6985ad98f (stdio): tools/list with no desktop app to reach (the headless engine serves no studio.sock), so each action tool's schema is studio-mcp's own, not one Studio described",
                    "count": len(studio["tools"]),
                    **studio,
                },
            },
        )
    finally:
        engine.stop()
        engine.cleanup(keep_log_to=out / "lists.engine.log")
    return 0


def sha256(path):
    import hashlib
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def cmd_manifest(a):
    """MANIFEST.tsv for the renders in `a.renders`, each checked against
    the same session in every `a.against` run; and INPUTS.tsv for the
    generated media the sessions were staged with (`a.work`)."""
    renders = Path(a.renders)
    cols = ["file", "sha256", "frames", "channels", "rate", "format", "peak", "peak_dbfs",
            "lufs_engine", "true_peak_engine", "seconds", "self_identical", "command"]
    if a.switches:
        cols.append("switches")
    lines = ["\t".join(cols)]
    for name in [n for n in SESSIONS if (renders / f"{n}.wav").exists()]:
        wav = renders / f"{name}.wav"
        rate, ch, bits, tag, frames, vals, raw = read_wav(wav)
        peak = max((abs(v) for v in vals), default=0.0)
        answer = json.loads((renders / f"{name}.json").read_text())
        same = []
        for other in a.against:
            if not (Path(other) / f"{name}.wav").exists():
                continue
            o = read_wav(Path(other) / f"{name}.wav")
            same.append(o[6] == raw and o[:5] == (rate, ch, bits, tag, frames))
        args = json.dumps(answer["args"] | {"to_file": f"<out>/{name}.wav"}, sort_keys=True)
        steps = answer.get("steps") or [["SESSION_OPEN", {"path": f"<staged>/{name}/{SESSIONS[name]['song']}"}]]
        command = "; ".join(f"{act} {json.dumps(arg, sort_keys=True, separators=(',', ':'))}" for act, arg in steps) + f"; MIX_RENDER {args}"
        switches = [f"{k}={v}" for k, v in sorted((answer.get("env") or {}).items())]
        switches += [f"staged without *{suffix}" for suffix in answer.get("dropped") or []]
        if answer["args"].get("full"):
            switches.append("MIX_RENDER full:true")
        row = [
            f"{name}.wav", sha256(wav), frames, ch, rate, "f32" if tag == 3 else f"pcm{bits}",
            f"{peak:.9g}", f"{20 * math.log10(peak):.4f}" if peak > 0 else "-inf",
            answer["answer"]["lufs"], answer["answer"]["true_peak"], answer["answer"]["seconds"],
            ("yes" if all(same) else "no") + f" ({sum(same)}/{len(same)})",
            command,
        ]
        if a.switches:
            row.append(", ".join(switches) or "none")
        lines.append("\t".join(str(x) for x in row))
    Path(a.out).write_text("\n".join(lines) + "\n")
    if a.work:
        work = Path(a.work)
        rows = ["session\tfile\tsha256\tbytes"]
        for name in [n for n in SESSIONS if (work / n).is_dir()]:
            for f in sorted((work / name).rglob("*.wav")):
                rows.append(f"{name}\t{f.relative_to(work / name)}\t{sha256(f)}\t{f.stat().st_size}")
        Path(a.inputs).write_text("\n".join(rows) + "\n")
    return 0


def main():
    p = argparse.ArgumentParser()
    sub = p.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("render")
    r.add_argument("--bin", required=True)
    r.add_argument("--sources", required=True, help="tests/fixtures of the old tree")
    r.add_argument("--media", required=True, help="the old fixture test's runs folder")
    r.add_argument("--out", required=True)
    r.add_argument("--work", required=True, help="where the sessions are staged")
    r.add_argument("--run", required=True)
    r.add_argument("--full", action="store_true", help="MIX_RENDER full: true (no listen cache)")
    r.add_argument("--env", action="append", default=[], metavar="KEY=VALUE", help="set for the engine (a switch; recorded in each render's .json)")
    r.add_argument("--then", action="append", default=[], metavar="ACTION=JSON", help="an action run after opening, before the render (recorded as a step, its answer kept)")
    r.add_argument("--drop", action="append", default=[], metavar="SUFFIX", help="leave staged files ending in SUFFIX out (the prepared set: `.kf`, so no chart is applied)")
    r.add_argument("--home", choices=["user", "sandbox"], default="sandbox", help="the engine's HOME: a private empty one (default) or the user's")
    r.add_argument("sessions", nargs="*")
    l = sub.add_parser("lists")
    l.add_argument("--bin", required=True)
    l.add_argument("--out", required=True)
    l.add_argument("--studio-mcp")
    l.add_argument("--seeds", help="a text file whose ACTION_IDS seed the prefixes asked for")
    s = sub.add_parser("stats")
    s.add_argument("files", nargs="+")
    c = sub.add_parser("compare")
    c.add_argument("a")
    c.add_argument("b")
    m = sub.add_parser("manifest")
    m.add_argument("--renders", required=True)
    m.add_argument("--against", nargs="*", default=[], help="other runs' folders to check each render against")
    m.add_argument("--out", required=True)
    m.add_argument("--work", help="the staged sessions, for INPUTS.tsv")
    m.add_argument("--inputs")
    m.add_argument("--switches", action="store_true", help="add a column naming the switches each render was made with")
    a = p.parse_args()
    return {"render": cmd_render, "lists": cmd_lists, "stats": cmd_stats, "compare": cmd_compare, "manifest": cmd_manifest}[a.cmd](a)


if __name__ == "__main__":
    sys.exit(main())
