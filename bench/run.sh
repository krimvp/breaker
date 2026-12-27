#!/bin/sh
# Builds the three benchmark programs and runs them one after another, RUNS times (10 unless
# set). Raw lines go to results/raw.tsv: run, impl, workload, threads, then either the median
# nanoseconds per call, or for `outage` the ok, failed and rejected call counts.
set -eu
cd "$(dirname "$0")"
BLOOD=${BLOOD:-blood}
RUNS=${RUNS:-10}
mkdir -p results

(cd .. && "$BLOOD" build breaker.bench.main -o bench/blood/breaker-bench)
(cd rust && cargo build --release --quiet)
(cd go && go build -o breaker-bench .)

: > results/raw.tsv
run=1
while [ "$run" -le "$RUNS" ]; do
    {
        ./blood/breaker-bench
        ./rust/target/release/breaker-bench
        ./go/breaker-bench
    } | awk -v run="$run" '{ print run "\t" $0 }' | tee -a results/raw.tsv
    run=$((run + 1))
done
