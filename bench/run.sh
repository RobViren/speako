#!/bin/bash
# Waits for a quiet CPU, runs `speako bench` on bench/sentences.txt and appends the summary to bench/perf.txt.
# usage: bench/run.sh [speako bench options, e.g. -t 4]
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root" && cargo build -q --release || exit 1
out=$("$root/bench/quiet.sh" 10 "$root/target/release/speako" bench "$@" "$root/bench/sentences.txt" 2>&1) || { echo "$out"; exit 1; }
echo "$out"
{ echo "$(date -u +%F) $(git rev-parse --short HEAD)$(git diff --quiet || echo +dirty) $(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2 | xargs) args: $*"
  grep -E '^(quiet|load|total|idle)' <<<"$out" | sed 's/^/  /'; } >> "$root/bench/perf.txt"
