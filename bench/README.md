# Benchmarks

Three programs time the same workloads: [blood/bench.blood](blood/bench.blood), [rust/src/main.rs](rust/src/main.rs) and [go/main.go](go/main.go).

| Name | What it is |
|---|---|
| breaker | This library, in Blood |
| Rust port | The same design ported to Rust line for line ([rust/src/port.rs](rust/src/port.rs)) |
| Blood mutex | The closed and open logic behind one `std.sync.Mutex`, with no half-open state |
| failsafe | The [failsafe](https://crates.io/crates/failsafe) crate, 1.3.0 |
| gobreaker | [sony/gobreaker](https://github.com/sony/gobreaker), 2.4.0 |

## Results

Apple M1 Pro (10 cores), macOS 26.6, on 2026-12-27. Blood 0.0.25, Rust 1.93.0, Go 1.25.5.

<!-- bench:tables:begin -->
| Workload | Threads | breaker (Blood) | Rust port | Blood mutex | failsafe | gobreaker |
|---|---|---:|---:|---:|---:|---:|
| Closed | 1 | 1.78 ns | 1.67 ns | 25.4 ns | 20.7 ns | 158 ns |
| 1 in 10 fails | 1 | 4.24 ns | 6.61 ns | 25.4 ns | 20.8 ns | 160 ns |
| Open, rejecting | 1 | 13.7 ns | 30.0 ns | 31.2 ns | 35.6 ns | 86.4 ns |
| Closed | 8 | 0.24 ns | 0.39 ns | 110 ns | 52.8 ns | 434 ns |
| 1 in 10 fails | 8 | 2.08 ns | 5.09 ns | 117 ns | 50.8 ns | 437 ns |

| Outage scenario | Language | Calls served / s | Failed calls per outage |
|---|---|---:|---:|
| breaker | Blood | 14.0 M | 31 |
| rust port | Rust | 13.5 M | 31 |
| failsafe | Rust | 1.8 M | 50 |
| gobreaker | Go | 0.9 M | 27 |
| no breaker | Blood | 13.9 M | 353,784 |
| no breaker | Rust | 13.7 M | 340,431 |
| no breaker | Go | 11.3 M | 286,419 |
<!-- bench:tables:end -->

The first table is the median time per guarded call. The second is the median of five 2-second runs.

## Workloads

Every breaker opens after 5 failures in a row.

- **Closed**: every call succeeds.
- **1 in 10 fails**: every tenth call fails, so the breaker counts failures but never opens.
- **Open, rejecting**: the breaker is open with a one-hour cooldown, and every call is rejected.
- **8 threads**: eight threads share one breaker. The time is wall time divided by all calls.
- **Outage scenario**: eight threads share one breaker with a 1 ms cooldown for 2 seconds. Each call reads the clock and hashes 256 bytes (FNV-1a). The dependency is down for the last 20 ms of every 100 ms, which makes 20 outages. A call that reaches it then is a failed call.

Each single-thread number is the median of 15 samples of 5 million calls, after a warm-up. Each 8-thread number is the median of 15 samples of 1 million calls per thread.

## Reading them

- **Blood and Rust are level.** The port matches `breaker` on the closed path and is slower where the clock is read. Rust's `Instant` costs more than Blood's clock on macOS.
- **The gap to failsafe and gobreaker is design, not language.** Both take a lock on every call, and gobreaker also reads the clock twice.
- **These are nanoseconds.** Behind a network call that takes a millisecond, no breaker here is measurable. The difference shows when calls are short and many threads share one breaker, as in the outage scenario.
- **Contended numbers are noisy.** The 8-thread results for the mutex-based breakers moved by up to 2× between runs, and `breaker`'s closed path at 8 threads moved between 0.24 and 0.36 ns. Read the large ratios there as orders of magnitude.
- Rust is built with `overflow-checks = true`, because Blood keeps overflow checks in release builds.

## Run them

```sh
./run.sh
```

```sh
python3 render.py
```

`run.sh` needs `blood`, `cargo` and `go`, and writes [results/raw.tsv](results/raw.tsv). `render.py` copies the numbers into this file, the top-level README and the landing page.
