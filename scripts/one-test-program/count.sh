#!/usr/bin/env bash
# usage: count.sh <worktree> <logname> <pkg...> : total tests (cargo test -- --list) per package
wt=$1; log=$2; shift 2
cd "$wt" || exit 1
mkdir -p target/tmp
for p in "$@"; do
  n=$(CARGO_INCREMENTAL=0 timeout 3000 direnv exec . cargo test -p "$p" -- --list 2>/dev/null | grep -c ': test$')
  echo "$p $n"
done > "target/tmp/$log.txt" 2>&1
echo "EXIT 0" >> "target/tmp/$log.txt"
