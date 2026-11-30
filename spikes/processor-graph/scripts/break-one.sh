#!/usr/bin/env bash
# Break one thing, run the test that guards it, show why it failed, restore.
# usage: scripts/break-one.sh <file> <python-replace-old> <python-replace-new> <cargo test args...>
set -u
cd "$(dirname "$0")/.."
file=$1; old=$2; new=$3; shift 3
# It restores from git, so refuse a file with work git doesn't have yet.
if ! git ls-files --error-unmatch -- "$file" >/dev/null 2>&1 || ! git diff --quiet HEAD -- "$file"; then
    echo "refusing: $file is untracked or has uncommitted changes; commit first" >&2
    exit 2
fi
python3 - "$file" "$old" "$new" <<'EOF'
import sys
p, old, new = sys.argv[1:]
s = open(p).read()
assert s.count(old) == 1, f"expected one match in {p}"
open(p, 'w').write(s.replace(old, new))
EOF
timeout 600 cargo test -q "$@" 2>&1 | grep -E "panicked|assertion|left:|right:|allocated|test result|error\[|FAILED" | head -8
echo "exit ${PIPESTATUS[0]}"
git checkout -- "$file"
git diff --stat
