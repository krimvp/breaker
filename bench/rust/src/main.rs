//! Rust side of the benchmark. It times `port` (this repository's breaker, ported to Rust)
//! and the `failsafe` crate on the workloads described in `bench/README.md`.

mod port;

use failsafe::{backoff, failure_policy, CircuitBreaker, Config as FailsafeConfig, Error as FailsafeError};
use std::hint::black_box;
use std::time::{Duration, Instant};

const SAMPLES: usize = 15;
const CALLS: u64 = 5_000_000;
const THREADS: usize = 8;
const CALLS_PER_THREAD: u64 = 1_000_000;
const THRESHOLD: u64 = 5;
/// A run of failures no workload reaches. With several threads failing one call in ten, five
/// failures do line up in a row sooner or later, and a breaker that opened would time
/// rejections for the rest of the run.
const NEVER: u64 = 1_000_000_000;
const HOUR_NS: u64 = 3_600_000_000_000;
const OUTAGE_RUNS: usize = 5;
const OUTAGE_NS: u64 = 2_000_000_000;
const OUTAGE_COOLDOWN_NS: u64 = 1_000_000;

struct Down;

enum Outcome {
    Ok(u64),
    Failed,
    Rejected,
}

/// One breaker under test. `guard` runs `op` under it.
trait Guard: Sync {
    fn guard(&self, op: impl FnOnce() -> Result<u64, Down>) -> Outcome;
    fn trip(&self);
}

impl Guard for port::Breaker {
    #[inline]
    fn guard(&self, op: impl FnOnce() -> Result<u64, Down>) -> Outcome {
        match self.call(op) {
            Ok(Ok(v)) => Outcome::Ok(v),
            Ok(Err(Down)) => Outcome::Failed,
            Err(_) => Outcome::Rejected,
        }
    }
    fn trip(&self) {
        self.trip_at(self.now_ns())
    }
}

struct Failsafe<C>(C);

impl<C: CircuitBreaker + Sync> Guard for Failsafe<C> {
    #[inline]
    fn guard(&self, op: impl FnOnce() -> Result<u64, Down>) -> Outcome {
        match self.0.call(op) {
            Ok(v) => Outcome::Ok(v),
            Err(FailsafeError::Inner(Down)) => Outcome::Failed,
            Err(FailsafeError::Rejected) => Outcome::Rejected,
        }
    }
    fn trip(&self) {
        for _ in 0..THRESHOLD {
            let _ = self.0.call(|| Err::<u64, Down>(Down));
        }
    }
}

/// No breaker at all, for the outage scenario's baseline.
struct Bare;

impl Guard for Bare {
    #[inline]
    fn guard(&self, op: impl FnOnce() -> Result<u64, Down>) -> Outcome {
        match op() {
            Ok(v) => Outcome::Ok(v),
            Err(Down) => Outcome::Failed,
        }
    }
    fn trip(&self) {}
}

fn new_port(threshold: u64, cooldown_ns: u64) -> port::Breaker {
    port::Breaker::new(port::Config {
        failure_threshold: threshold,
        cooldown_ns,
        probes: 1,
        success_threshold: 1,
    })
}

fn new_failsafe(threshold: u64, cooldown_ns: u64) -> Failsafe<impl CircuitBreaker + Sync> {
    let wait = backoff::constant(Duration::from_nanos(cooldown_ns));
    let policy = failure_policy::consecutive_failures(threshold as u32, wait);
    Failsafe(FailsafeConfig::new().failure_policy(policy).build())
}

/// failsafe's own rate policy: open when under half of at least 20 calls in 10 seconds succeed.
fn new_failsafe_rate() -> Failsafe<impl CircuitBreaker + Sync> {
    let wait = backoff::constant(Duration::from_nanos(HOUR_NS));
    let policy = failure_policy::success_rate_over_time_window(0.5, 20, Duration::from_secs(10), wait);
    Failsafe(FailsafeConfig::new().failure_policy(policy).build())
}

#[inline]
fn call<G: Guard>(g: &G, i: u64, flaky: bool) -> u64 {
    match g.guard(|| if flaky && i % 10 == 9 { Err(Down) } else { Ok(i) }) {
        Outcome::Ok(v) => v,
        _ => 0,
    }
}

fn run<G: Guard>(g: &G, calls: u64, flaky: bool) -> u64 {
    let mut acc = 0u64;
    for i in 0..calls {
        acc = acc.wrapping_add(black_box(call(g, i, flaky)));
    }
    acc
}

fn report(name: &str, workload: &str, threads: usize, mut samples: Vec<u64>, calls: u64) {
    samples.sort();
    let ps = samples[samples.len() / 2] as u128 * 1_000 / calls as u128;
    println!("{name}\t{workload}\t{threads}\t{}.{:03}", ps / 1_000, ps % 1_000);
}

fn bench<G: Guard>(name: &str, workload: &str, g: &G, flaky: bool, open: bool) {
    if open {
        g.trip();
    }
    black_box(run(g, CALLS / 10, flaky));
    let samples = (0..SAMPLES)
        .map(|_| {
            let start = Instant::now();
            black_box(run(g, CALLS, flaky));
            start.elapsed().as_nanos() as u64
        })
        .collect();
    report(name, workload, 1, samples, CALLS);
}

fn bench_shared<G: Guard>(name: &str, workload: &str, g: &G, flaky: bool, open: bool) {
    if open {
        g.trip();
    }
    let samples = (0..SAMPLES)
        .map(|_| {
            let start = Instant::now();
            std::thread::scope(|s| {
                for _ in 0..THREADS {
                    s.spawn(|| black_box(run(g, CALLS_PER_THREAD, flaky)));
                }
            });
            start.elapsed().as_nanos() as u64
        })
        .collect();
    report(name, workload, THREADS, samples, CALLS_PER_THREAD * THREADS as u64);
}

/// FNV-1a over 256 bytes, seeded so that no compiler can hoist it out of the request loop.
#[inline]
fn fnv1a(buf: &[u8; 256], seed: u64) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64 ^ seed;
    for &byte in buf {
        hash = (hash ^ byte as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// The dependency of the outage scenario: it hashes 256 bytes, and it is down for the last
/// 20 ms of every 100 ms.
#[inline]
fn dependency(buf: &[u8; 256], now_ns: u64) -> Result<u64, Down> {
    let hash = fnv1a(buf, now_ns);
    if (now_ns / 1_000_000) % 100 >= 80 {
        Err(Down)
    } else {
        Ok(hash)
    }
}

fn outage<G: Guard>(name: &str, g: &G) {
    let base = Instant::now();
    let totals = std::thread::scope(|s| {
        let workers: Vec<_> = (0..THREADS)
            .map(|t| {
                s.spawn(move || {
                    let buf = [t as u8 + 1; 256];
                    let (mut ok, mut failed, mut rejected, mut acc) = (0u64, 0u64, 0u64, 0u64);
                    loop {
                        let now = base.elapsed().as_nanos() as u64;
                        if now >= OUTAGE_NS {
                            break;
                        }
                        match g.guard(|| dependency(&buf, now)) {
                            Outcome::Ok(v) => {
                                ok += 1;
                                acc = acc.wrapping_add(v);
                            }
                            Outcome::Failed => failed += 1,
                            Outcome::Rejected => rejected += 1,
                        }
                    }
                    black_box(acc);
                    (ok, failed, rejected)
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap()).fold((0, 0, 0), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2))
    });
    println!("{name}\toutage\t{THREADS}\t{}\t{}\t{}", totals.0, totals.1, totals.2);
}

fn main() {
    bench("rust-port", "closed", &new_port(THRESHOLD, HOUR_NS), false, false);
    bench("rust-port", "flaky", &new_port(THRESHOLD, HOUR_NS), true, false);
    bench("rust-port", "open", &new_port(THRESHOLD, HOUR_NS), false, true);
    bench_shared("rust-port", "closed", &new_port(THRESHOLD, HOUR_NS), false, false);
    bench_shared("rust-port", "flaky", &new_port(NEVER, HOUR_NS), true, false);
    bench_shared("rust-port", "open", &new_port(THRESHOLD, HOUR_NS), false, true);

    bench("failsafe", "closed", &new_failsafe(THRESHOLD, HOUR_NS), false, false);
    bench("failsafe", "flaky", &new_failsafe(THRESHOLD, HOUR_NS), true, false);
    bench("failsafe", "open", &new_failsafe(THRESHOLD, HOUR_NS), false, true);
    bench_shared("failsafe", "closed", &new_failsafe(THRESHOLD, HOUR_NS), false, false);
    bench_shared("failsafe", "flaky", &new_failsafe(NEVER, HOUR_NS), true, false);
    bench_shared("failsafe", "open", &new_failsafe(THRESHOLD, HOUR_NS), false, true);
    bench("failsafe", "rate", &new_failsafe_rate(), true, false);
    bench_shared("failsafe", "rate", &new_failsafe_rate(), true, false);

    for _ in 0..OUTAGE_RUNS {
        outage("rust-port", &new_port(THRESHOLD, OUTAGE_COOLDOWN_NS));
        outage("failsafe", &new_failsafe(THRESHOLD, OUTAGE_COOLDOWN_NS));
        outage("rust-none", &Bare);
    }
}
