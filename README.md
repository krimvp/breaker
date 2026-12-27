# breaker

A lock-free circuit breaker for [Blood](https://blood-lang.org). It stops calling a dependency that keeps failing, waits, then lets a few trial calls through to see whether it has recovered.

- **Lock-free.** A call on a closed breaker is one atomic load in and one out.
- **No allocations**, no FFI and no capabilities. The clock is always the caller's.
- **Linear permits.** Code that admits a call and forgets to report it doesn't compile.

[Landing page](https://krimvp.github.io/breaker/) · [Benchmarks](bench/README.md)

Written against Blood `0.0.25`, which is pre-alpha.

## Install

```sh
blood pkg add github:krimvp/breaker@v0.1.0
```

## Use

Wrap a call. `.Ok` is a success and `.Err` a failure. A rejected call never runs the closure:

```blood
let b = breaker.Breaker.new(failure_threshold: 3, cooldown_ns: 30_000_000_000)?

let reply = try {
    b.call() { fetch(url) }?
} catch {
    breaker.Rejected { .. } => .Err(HttpError { status: 503 })
}
```

Count only the errors that say something about the dependency:

```blood
let reply = b.call_if({ => fetch(url) }, { e => e.status >= 500 })?
```

Or hold the permit yourself. Leave out either branch and the compiler stops you:

```blood
let permit = b.acquire()?
let reply = try ping(host)
if reply.is_ok() {
    b.record_success(move permit)
} else {
    b.record_failure(move permit)
}
```

Every call that reads the clock has an `_at` twin that takes a timestamp, so tests need no clock:

```blood
let permit = b.acquire_at(5_000)?
b.record_failure_at(move permit, 5_200)
assert b.retry_after_at(5_700) == 500
```

Also: `cancel`, `trip`, `reset`, `state`, `failures` and `retry_after`. The same calls run as tests in [readme_tests.blood](readme_tests.blood).

## States

| State | Calls | Leaves when |
|---|---|---|
| Closed | All admitted | `failure_threshold` failures in a row open it |
| Open | All rejected | `cooldown_ns` has passed, and the next call turns it half-open |
| Half-open | At most `probes` at once | `success_threshold` successes close it, one failure reopens it |

A permit from before a state change is ignored when it reports, so a slow call can't close a breaker that opened while it ran.

## Configuration

| Field | Default | Meaning |
|---|---|---|
| `failure_threshold` | `5` | Failures in a row that open the breaker |
| `cooldown_ns` | 30 s | Time it stays open before the first probe |
| `probes` | `1` | Probes that may run at once while half-open |
| `success_threshold` | `1` | Probe successes that close it |

## Benchmarks

<!-- bench:readme:begin -->
| Time per guarded call | breaker | failsafe (Rust) | gobreaker (Go) |
|---|---:|---:|---:|
| Closed, 1 thread | 1.78 ns | 20.7 ns | 158 ns |
| Open, rejecting, 1 thread | 13.7 ns | 35.6 ns | 86.4 ns |
| Closed, 8 threads | 0.24 ns | 52.8 ns | 434 ns |

Apple M1 Pro, medians of 15 runs. The same design ported to Rust takes 1.67 ns on the closed path, so the gap is the design and not the language.

With 8 threads sharing one breaker through 20 short outages, breaker serves 14.0 M calls a second, failsafe 1.8 M and gobreaker 0.9 M.
<!-- bench:readme:end -->

Method, all workloads and caveats are in [bench/README.md](bench/README.md).

## Not here yet

Opening on a failure rate over a window, a limit on time spent half-open, slow calls counting as failures, and hooks for state changes.

## Develop

```sh
blood test
```

```sh
blood check && blood lint
```

## License

[MIT](LICENSE). The fonts in `docs/fonts` are under the SIL Open Font License.
