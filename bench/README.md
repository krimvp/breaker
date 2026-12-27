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
| Closed | 1 | 1.87 ns | 1.67 ns | 26.1 ns | 20.7 ns | 158 ns |
| 1 in 10 fails | 1 | 4.42 ns | 6.60 ns | 26.1 ns | 20.7 ns | 159 ns |
| Open, rejecting | 1 | 19.0 ns | 30.0 ns | 31.5 ns | 35.5 ns | 86.2 ns |
| Closed | 8 | 0.26 ns | 0.30 ns | 134 ns | 49.3 ns | 436 ns |
| 1 in 10 fails | 8 | 29.4 ns | 40.3 ns | 137 ns | 50.7 ns | 438 ns |
| Open, rejecting | 8 | 65.0 ns | 4.14 ns | 126 ns | 77.1 ns | 214 ns |
| Rate mode | 1 | 25.0 ns | n/a | n/a | 121 ns | 161 ns |
| Rate mode | 8 | 80.7 ns | n/a | n/a | 247 ns | 443 ns |
| Window of calls | 1 | 10.4 ns | n/a | n/a | n/a | n/a |
| Window of calls | 8 | 88.5 ns | n/a | n/a | n/a | n/a |
| Closed, watched | 1 | 4.61 ns | n/a | n/a | n/a | n/a |

| Outage scenario | Language | Calls served / s | Failed calls per outage |
|---|---|---:|---:|
| breaker | Blood | 13.8 M | 31 |
| rust port | Rust | 13.3 M | 31 |
| failsafe | Rust | 1.8 M | 50 |
| gobreaker | Go | 0.9 M | 27 |
| no breaker | Blood | 13.9 M | 346,697 |
| no breaker | Rust | 13.3 M | 333,063 |
| no breaker | Go | 12.0 M | 297,211 |
<!-- bench:tables:end -->

The first table is the time per guarded call, the second the outage scenario. Every number is the median of 10 full runs of all three programs, one after another.

## How much they move

<!-- bench:spread:begin -->
| Workload | Threads | breaker, lowest to highest run | failsafe, lowest to highest run | gobreaker, lowest to highest run |
|---|---|---:|---:|---:|
| Closed | 1 | 1.85 to 1.98 ns (1.07×) | 20.6 to 35.9 ns (1.74×) | 157 to 173 ns (1.11×) |
| 1 in 10 fails | 1 | 4.40 to 4.48 ns (1.02×) | 20.6 to 35.1 ns (1.70×) | 158 to 168 ns (1.07×) |
| Open, rejecting | 1 | 18.9 to 19.2 ns (1.01×) | 35.3 to 54.6 ns (1.55×) | 85.6 to 89.7 ns (1.05×) |
| Closed | 8 | 0.24 to 0.47 ns (1.96×) | 32.2 to 52.3 ns (1.62×) | 371 to 442 ns (1.19×) |
| 1 in 10 fails | 8 | 20.0 to 31.1 ns (1.55×) | 33.4 to 52.6 ns (1.57×) | 398 to 441 ns (1.11×) |
| Open, rejecting | 8 | 63.4 to 82.0 ns (1.29×) | 57.7 to 79.4 ns (1.38×) | 193 to 215 ns (1.12×) |
| Rate mode | 1 | 24.9 to 26.5 ns (1.06×) | 120 to 126 ns (1.05×) | 161 to 169 ns (1.05×) |
| Rate mode | 8 | 60.7 to 86.2 ns (1.42×) | 179 to 255 ns (1.43×) | 439 to 445 ns (1.01×) |
| Window of calls | 1 | 10.3 to 10.9 ns (1.05×) | n/a | n/a |
| Window of calls | 8 | 44.0 to 97.4 ns (2.21×) | n/a | n/a |
| Closed, watched | 1 | 4.60 to 4.67 ns (1.02×) | n/a | n/a |
<!-- bench:spread:end -->

- **One thread: steady.** `breaker` stayed within 7% on every workload across the ten runs. The others were as steady except in a disturbed run, where failsafe read up to 1.7× and the Rust port up to 2× slower.
- **Eight threads: not steady.** The numbers move by 1.3× to 2.2× between runs for `breaker`, and by up to 5× for the Rust port's closed path. Sharing one cache line between eight threads depends on which cores the threads land on and on what else the machine is doing.
- **The machine was not idle.** Other programs were running during about half of the runs. In three of them the outage scenario's Blood baseline with no breaker fell by a quarter or more. No run is left out: the median of ten carries them.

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

Within one run, each single-thread number is the median of 15 samples of 5 million calls, after a warm-up, each 8-thread number is the median of 15 samples of 1 million calls per thread, and the outage scenario is the median of five 2-second repeats. The tables show the median of 10 such runs.

## Reading them

- **Blood and Rust are level.** The port has only the original mode. It is a little ahead on the closed path, where `breaker` now also checks whether the call needs timing, and slower where the clock is read. Rust's `Instant` costs more than Blood's clock on macOS.
- **Counting rejections costs about 4 ns a rejection** on one thread. With 8 threads all being rejected, they contend for that one counter, and the port, which counts nothing, is far ahead there.
- **The gap to failsafe and gobreaker is design, not language.** Both take a lock on every call, and gobreaker also reads the clock twice.
- **Rate mode costs more than the default.** It reads the clock and adds to a shared counter on every call, so eight threads contend for one cache line. The three windows also differ: `breaker` slides, gobreaker starts over every interval, and failsafe keeps a moving average.
- **A window of calls reads no clock**, so one thread pays less for it than for a window of time. Every call still adds to one shared counter.
- **A watcher costs two more atomic loads per call**, to see whether the state changed.
- **These are nanoseconds.** Behind a network call that takes a millisecond, no breaker here is measurable. The difference shows when calls are short and many threads share one breaker, as in the outage scenario.
- **Contended numbers are noisy.** See the table above, and read the large ratios at 8 threads as orders of magnitude.
- Rust is built with `overflow-checks = true`, because Blood keeps overflow checks in release builds.

## Run them

```sh
./run.sh
```

```sh
python3 render.py
```

`run.sh` needs `blood`, `cargo` and `go`, takes about 75 minutes for its 10 runs (`RUNS=1 ./run.sh` for a quick one), and writes [results/raw.tsv](results/raw.tsv). `render.py` copies the numbers into this file, the top-level README and the landing page.
