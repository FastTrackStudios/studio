#!/usr/bin/env bash
# usage: capped.sh <worktree> <logname> <cargo args...>  -- 24 GB memory cap, no swap, 15 min, 8 jobs
wt=$1; log=$2; shift 2
cd "$wt" || exit 1
mkdir -p target/tmp
( CARGO_INCREMENTAL=0 systemd-run --user --scope -q -p MemoryMax=24G -p MemorySwapMax=0 timeout 15m direnv exec . cargo "$@" ; echo "EXIT $?" ) > "target/tmp/$log.log" 2>&1
