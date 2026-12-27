# breaker

A lock-free circuit breaker for [Blood](https://blood-lang.org). It stops calling a dependency that keeps failing, waits, then lets a few trial calls through to see whether it has recovered.

- **Lock-free.** A call on a closed breaker is one atomic load in and one out.
- **No allocations**, no FFI and no capabilities. The clock is always the caller's.
- **Linear permits.** Code that admits a call and forgets to report it doesn't compile.
- **Opens on what you choose:** failures in a row, a failure rate over a window of time or of calls, slow calls, or probes that hang.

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

Also: `cancel`, `trip`, `reset`, `state`, `failures`, `window`, `stats` and `retry_after`. The same calls run as tests in [readme_tests.blood](readme_tests.blood).

## What opens it

By default, `failure_threshold` failures in a row. Set `window_ns` to judge a failure rate instead: here, half of at least 20 calls in the last 10 seconds.

```blood
let b = breaker.Breaker.new(window_ns: 10_000_000_000, failure_rate: 50, min_calls: 20)?
```

Or set `window_calls` for a window that doesn't depend on time: here, half of about the last 100 calls.

```blood
let b = breaker.Breaker.new(window_calls: 100, failure_rate: 50)?
```

Count a call that succeeds too slowly as a failure, and count probes that hang as failed:

```blood
let b = breaker.Breaker.new(slow_call_ns: 2_000_000_000, probe_timeout_ns: 5_000_000_000)?
```

Or judge slow calls by a rate of their own. This one opens when half the calls fail, or when 80% of them take 2 seconds or more:

```blood
let b = breaker.Breaker.new(window_calls: 100, slow_call_ns: 2_000_000_000, slow_call_rate: 80)?
```

## How long it stays open

`cooldown_ns`, every time. Set `cooldown_max_ns` and the wait doubles after each failed probe instead: here 1 second, then 2, 4 and so on up to a minute. It goes back to 1 second once the breaker closes.

```blood
let b = breaker.Breaker.new(cooldown_ns: 1_000_000_000, cooldown_max_ns: 60_000_000_000)?
```

## Counters

A breaker counts the calls it rejected and the times it opened:

```blood
let seen = b.stats()
note(seen.rejected, seen.opened)
```

## State changes

Ask after a call. Of all the callers that ask, exactly one is handed each change:

```blood
let reply = try b.call() { fetch(url) }
b.on_change() { change => note(change.from, change.to) }
```

Or store a watcher with the breaker, and it is told without being asked. A watcher is any type with a `changed` function:

```blood
struct Opens { count: std.sync.Atomic<u64> }

impl breaker.Watcher for Opens {
    fn changed(o: Opens, change: breaker.Change) {
        if change.to == breaker.State.Open {
            let _ = o.count.fetch_add(1, std.sync.Ordering.AcqRel)
        }
    }
}

let w = breaker.Breaker.new()?.watch(Opens { count: std.sync.Atomic.new<u64>(0) })
let reply = try w.call() { fetch(url) }
```

A watcher can't use services such as logging, because Blood keeps stored code free of them. Use `on_change` for that.

## States

| State | Calls | Leaves when |
|---|---|---|
| Closed | All admitted | `failure_threshold` failures in a row open it, or a `failure_rate` over a window |
| Open | All rejected | `cooldown_ns` has passed, and the next call turns it half-open |
| Half-open | At most `probes` at once | `success_threshold` successes close it, one failure reopens it |

A permit from before a state change is ignored when it reports, so a slow call can't close a breaker that opened while it ran.

## Configuration

| Field | Default | Meaning |
|---|---|---|
| `failure_threshold` | `5` | Failures in a row that open the breaker |
| `cooldown_ns` | 30 s | Time it stays open before the first probe |
| `cooldown_max_ns` | off | The wait doubles after each failed probe, up to this |
| `probes` | `1` | Probes that may run at once while half-open |
| `success_threshold` | `1` | Probe successes that close it |
| `window_ns` | off | Sliding window of time for the failure rate. With a window, `failure_threshold` isn't used |
| `window_calls` | off | Sliding window of calls instead. Set one of the two |
| `failure_rate` | `50` | Percentage of the window's calls that must fail to open the breaker |
| `min_calls` | `20` | Calls the window must hold before its rate is judged |
| `slow_call_ns` | off | A success that takes this long counts as a failure |
| `slow_call_rate` | off | Percentage of the window's calls that must be slow to open the breaker. When set, slow calls no longer count as failures |
| `probe_timeout_ns` | off | Probes that hold every slot this long count as failed |

## Benchmarks

<!-- bench:readme:begin -->
| Time per guarded call | breaker | failsafe (Rust) | gobreaker (Go) |
|---|---:|---:|---:|
| Closed, 1 thread | 1.87 ns | 20.7 ns | 158 ns |
| Open, rejecting, 1 thread | 19.0 ns | 35.5 ns | 86.2 ns |
| Closed, 8 threads | 0.26 ns | 49.3 ns | 436 ns |
| Rate mode, 1 thread | 25.0 ns | 121 ns | 161 ns |
| Rate mode, 8 threads | 80.7 ns | 247 ns | 443 ns |

Apple M1 Pro, medians of 10 runs. The 8-thread numbers move between runs, some by 2× or more. The same design ported to Rust takes 1.67 ns on the closed path, so the gap is the design and not the language.

With 8 threads sharing one breaker through 20 short outages, breaker serves 13.8 M calls a second, failsafe 1.8 M and gobreaker 0.9 M.
<!-- bench:readme:end -->

Method, all workloads and caveats are in [bench/README.md](bench/README.md).

## Not here yet

A watcher that can use services such as logging. Blood keeps stored code free of them, so use `on_change` for that.

## Develop

```sh
blood test
```

```sh
blood check && blood lint
```

## License

[MIT](LICENSE). The fonts in `docs/fonts` are under the SIL Open Font License.
