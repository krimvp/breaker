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
| Closed | 1 | 1.86 ns | 1.67 ns | 26.7 ns | 20.7 ns | 157 ns |
| 1 in 10 fails | 1 | 4.42 ns | 6.59 ns | 26.6 ns | 20.7 ns | 159 ns |
| Open, rejecting | 1 | 19.0 ns | 30.0 ns | 31.4 ns | 35.5 ns | 85.8 ns |
| Closed | 8 | 0.26 ns | 0.23 ns | 118 ns | 52.0 ns | 438 ns |
| 1 in 10 fails | 8 | 30.9 ns | 31.1 ns | 118 ns | 51.0 ns | 443 ns |
| Open, rejecting | 8 | 55.7 ns | 4.01 ns | 128 ns | 79.1 ns | 211 ns |
| Rate mode | 1 | 25.1 ns | n/a | n/a | 121 ns | 161 ns |
| Rate mode | 8 | 87.7 ns | n/a | n/a | 254 ns | 444 ns |
| Window of calls | 1 | 10.4 ns | n/a | n/a | n/a | n/a |
| Window of calls | 8 | 94.7 ns | n/a | n/a | n/a | n/a |
| Closed, watched | 1 | 4.61 ns | n/a | n/a | n/a | n/a |

| Outage scenario | Language | Calls served / s | Failed calls per outage |
|---|---|---:|---:|
| breaker | Blood | 14.2 M | 31 |
| rust port | Rust | 13.7 M | 31 |
| failsafe | Rust | 1.8 M | 52 |
| gobreaker | Go | 1.0 M | 27 |
| no breaker | Blood | 14.2 M | 353,818 |
| no breaker | Rust | 13.8 M | 344,426 |
| no breaker | Go | 12.1 M | 303,340 |
<!-- bench:tables:end -->

The first table is the median time per guarded call. The second is the median of five 2-second runs.

## Workloads

Every breaker opens after 5 failures in a row.

- **Closed**: every call succeeds.
- **1 in 10 fails**: every tenth call fails, so the breaker counts failures but never opens. With 8 threads the failures of several threads can line up five in a row, so there the threshold is set out of reach.
- **Open, rejecting**: the breaker is open with a one-hour cooldown, and every call is rejected. `breaker` counts each rejection.
- **Rate mode**: each breaker uses its own time-window policy, set to open when half of at least 20 calls in 10 seconds failed. One call in ten fails, which never opens it. The Rust port and the Blood mutex have no rate mode.
- **Window of calls**: `breaker` judging half of the last 100 calls, with one call in ten failing. No clock is read. None of the others has a window counted in calls.
- **Closed, watched**: the closed workload through a `Watched` breaker, whose watcher is never told anything because the state never changes.
- **8 threads**: eight threads share one breaker. The time is wall time divided by all calls.
- **Outage scenario**: eight threads share one breaker with a 1 ms cooldown for 2 seconds. Each call reads the clock and hashes 256 bytes (FNV-1a). The dependency is down for the last 20 ms of every 100 ms, which makes 20 outages. A call that reaches it then is a failed call.

Each single-thread number is the median of 15 samples of 5 million calls, after a warm-up. Each 8-thread number is the median of 15 samples of 1 million calls per thread.

## Reading them

- **Blood and Rust are level.** The port has only the original mode. It is a little ahead on the closed path, where `breaker` now also checks whether the call needs timing, and slower where the clock is read. Rust's `Instant` costs more than Blood's clock on macOS.
- **Counting rejections costs about 4 ns a rejection** on one thread. With 8 threads all being rejected, they contend for that one counter, and the port, which counts nothing, is far ahead there.
- **The gap to failsafe and gobreaker is design, not language.** Both take a lock on every call, and gobreaker also reads the clock twice.
- **Rate mode costs more than the default.** It reads the clock and adds to a shared counter on every call, so eight threads contend for one cache line. The three windows also differ: `breaker` slides, gobreaker starts over every interval, and failsafe keeps a moving average.
- **A window of calls reads no clock**, so one thread pays less for it than for a window of time. Every call still adds to one shared counter.
- **A watcher costs two more atomic loads per call**, to see whether the state changed.
- **These are nanoseconds.** Behind a network call that takes a millisecond, no breaker here is measurable. The difference shows when calls are short and many threads share one breaker, as in the outage scenario.
- **Contended numbers are noisy.** The 8-thread results for the mutex-based breakers moved by up to 2× between runs, `breaker`'s closed path at 8 threads moved between 0.25 and 0.5 ns, its window of calls between 33 and 99 ns, and the Rust port's flaky workload at 8 threads between 15 and 31 ns. Read the large ratios there as orders of magnitude.
- Rust is built with `overflow-checks = true`, because Blood keeps overflow checks in release builds.

## Run them

```sh
./run.sh
```

```sh
python3 render.py
```

`run.sh` needs `blood`, `cargo` and `go`, and writes [results/raw.tsv](results/raw.tsv). `render.py` copies the numbers into this file, the top-level README and the landing page.
