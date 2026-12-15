#!/usr/bin/env python3
"""CI's first step on a pull request: has this commit already passed its checks on an agent's machine?

`just pr-merge` / `just pr-verify` (scripts/pr-verify.py) post each step of the PR's checks as a commit
status on its head commit, `local/fmt` … `local/scripts`, and a summary, `local/ci-pr`. This script reads
those statuses (GitHub's `GET /repos/{repo}/commits/{sha}/statuses`, newest first) and, when the
summary is green, so is every other `local/*` status, and each was posted by an account of ours, says
`skip=true`: the job's later steps then do nothing and `PR checks` still reports, green, in seconds.

Anything else (no statuses, one red or pending, another account's, the API failing) says `skip=false` and
the job runs as it always did. It never fails the job.

    SHA=<head commit> GITHUB_REPOSITORY=<owner/repo> GITHUB_TOKEN=<token> scripts/local-gate.py

It writes `skip=` to $GITHUB_OUTPUT and `LOCAL_CI_SKIP=` to $GITHUB_ENV, and the reason to the job's summary.
"""

from __future__ import annotations

import json
import os
import sys
import urllib.request

SUMMARY = "local/ci-pr"
# Who may vouch for a commit: the accounts `ci.yml`'s `runs-on` already trusts with the self-hosted pool.
ALLOWED = {"fts-forge[bot]", "Codys-Wright"}


def skip_ci(statuses: list[dict], allowed: set[str] = ALLOWED) -> tuple[bool, str]:
    """(skip, why). `statuses` is the API's list, newest first: the first of each context is its current state."""
    latest: dict[str, dict] = {}
    for status in statuses:
        context = status.get("context", "")
        if context.startswith("local/") and context not in latest:
            latest[context] = status
    if SUMMARY not in latest:
        return False, f"no {SUMMARY} status on this commit"
    not_green = sorted(c for c, s in latest.items() if s.get("state") != "success")
    if not_green:
        return False, "not green: " + ", ".join(not_green)
    strangers = sorted(c for c, s in latest.items() if (s.get("creator") or {}).get("login") not in allowed)
    if strangers:
        return False, "posted by an account that isn't ours: " + ", ".join(strangers)
    return True, f"{len(latest)} local status(es) green: {latest[SUMMARY].get('description', '')}"


def fetch(repo: str, sha: str, token: str) -> list[dict]:
    request = urllib.request.Request(
        f"https://api.github.com/repos/{repo}/commits/{sha}/statuses?per_page=100",
        headers={"Authorization": f"Bearer {token}", "Accept": "application/vnd.github+json", "X-GitHub-Api-Version": "2022-11-28"},
    )
    with urllib.request.urlopen(request, timeout=30) as response:
        return json.load(response)


def main() -> int:
    try:
        skip, why = skip_ci(fetch(os.environ["GITHUB_REPOSITORY"], os.environ["SHA"], os.environ["GITHUB_TOKEN"]))
    except Exception as error:  # the gate only ever saves work: when unsure, CI runs
        skip, why = False, f"could not read the statuses ({error}); running the checks"
    print(f"local-gate: {'skipping the checks' if skip else 'running the checks'}: {why}")
    for variable, line in (("GITHUB_OUTPUT", f"skip={str(skip).lower()}"), ("GITHUB_ENV", f"LOCAL_CI_SKIP={str(skip).lower()}")):
        if path := os.environ.get(variable):
            with open(path, "a") as out:
                out.write(line + "\n")
    if path := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(path, "a") as out:
            out.write(f"**Local checks:** {'passed on the agent that merged this, so CI skipped its own' if skip else 'not passed there'}: {why}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
