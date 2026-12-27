#!/bin/sh
# Builds the three benchmark programs and runs them one after another.
# Raw lines go to results/raw.tsv: impl, workload, threads, then either the median
# nanoseconds per call, or for `outage` the ok, failed and rejected call counts.
set -eu
cd "$(dirname "$0")"
BLOOD=${BLOOD:-blood}
mkdir -p results

(cd .. && "$BLOOD" build breaker.bench.main -o bench/blood/breaker-bench)
(cd rust && cargo build --release --quiet)
(cd go && go build -o breaker-bench .)

{
    ./blood/breaker-bench
    ./rust/target/release/breaker-bench
    ./go/breaker-bench
} | tee results/raw.tsv
