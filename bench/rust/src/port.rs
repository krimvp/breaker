//! `breaker` ported to Rust line for line: the same state word, the same compare-and-swap
//! transitions and the same lazy clock read. It exists so the benchmark can compare the two
//! languages on one design. A permit is `#[must_use]`, which warns but doesn't stop a caller
//! who forgets to report.

use std::sync::atomic::{AtomicU64, Ordering::*};
use std::time::Instant;

const TAG_CLOSED: u64 = 0;
const TAG_OPENING: u64 = 1;
const TAG_OPEN: u64 = 2;
const TAG_HALF_OPEN: u64 = 3;
const EPOCH_MASK: u64 = (1 << 30) - 1;
const PAYLOAD_MASK: u64 = (1 << 32) - 1;
const COUNT_MASK: u64 = (1 << 16) - 1;

#[derive(Clone, Copy)]
pub struct Config {
    pub failure_threshold: u64,
    pub cooldown_ns: u64,
    pub probes: u64,
    pub success_threshold: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rejected {
    pub half_open: bool,
    pub retry_after_ns: u64,
}

#[must_use = "report the call with record_success, record_failure or cancel"]
pub struct Permit {
    epoch: u64,
}

pub struct Breaker {
    word: AtomicU64,
    opened_at_ns: AtomicU64,
    config: Config,
    base: Instant,
}

#[inline]
fn pack(tag: u64, epoch: u64, payload: u64) -> u64 {
    (tag << 62) | (epoch << 32) | payload
}
#[inline]
fn epoch_of(word: u64) -> u64 {
    (word >> 32) & EPOCH_MASK
}
#[inline]
fn next_epoch(epoch: u64) -> u64 {
    (epoch + 1) & EPOCH_MASK
}
#[inline]
fn half_open_word(epoch: u64, in_flight: u64, successes: u64) -> u64 {
    pack(TAG_HALF_OPEN, epoch, (in_flight << 16) | successes)
}

impl Breaker {
    pub fn new(config: Config) -> Breaker {
        Breaker {
            word: AtomicU64::new(pack(TAG_CLOSED, 0, 0)),
            opened_at_ns: AtomicU64::new(0),
            config,
            base: Instant::now(),
        }
    }

    #[inline]
    pub fn now_ns(&self) -> u64 {
        self.base.elapsed().as_nanos() as u64
    }

    fn open_from(&self, cur: u64, now_ns: u64) -> Result<u64, u64> {
        let epoch = next_epoch(epoch_of(cur));
        let swapped = self.word.compare_exchange(cur, pack(TAG_OPENING, epoch, 0), AcqRel, Acquire);
        if swapped.is_ok() {
            self.opened_at_ns.store(now_ns, Release);
            self.word.store(pack(TAG_OPEN, epoch, 0), Release);
        }
        swapped
    }

    pub fn trip_at(&self, now_ns: u64) {
        let mut cur = self.word.load(Acquire);
        loop {
            let tag = cur >> 62;
            if tag == TAG_OPEN || tag == TAG_OPENING {
                return;
            }
            match self.open_from(cur, now_ns) {
                Ok(_) => return,
                Err(actual) => cur = actual,
            }
        }
    }

    pub fn acquire_at(&self, now_ns: u64) -> Result<Permit, Rejected> {
        let mut cur = self.word.load(Acquire);
        loop {
            let epoch = epoch_of(cur);
            let payload = cur & PAYLOAD_MASK;
            match cur >> 62 {
                TAG_CLOSED => return Ok(Permit { epoch }),
                TAG_OPENING => {
                    return Err(Rejected { half_open: false, retry_after_ns: self.config.cooldown_ns })
                }
                TAG_OPEN => {
                    let opened = self.opened_at_ns.load(Acquire);
                    let seen = self.word.load(Acquire);
                    if seen != cur {
                        cur = seen;
                        continue;
                    }
                    let ready_at = opened.saturating_add(self.config.cooldown_ns);
                    if now_ns < ready_at {
                        return Err(Rejected { half_open: false, retry_after_ns: ready_at - now_ns });
                    }
                    let probing = next_epoch(epoch);
                    match self.word.compare_exchange(cur, half_open_word(probing, 1, 0), AcqRel, Acquire) {
                        Ok(_) => return Ok(Permit { epoch: probing }),
                        Err(actual) => cur = actual,
                    }
                }
                _ => {
                    let (in_flight, successes) = (payload >> 16, payload & COUNT_MASK);
                    if in_flight >= self.config.probes {
                        return Err(Rejected { half_open: true, retry_after_ns: 0 });
                    }
                    let next = half_open_word(epoch, in_flight + 1, successes);
                    match self.word.compare_exchange(cur, next, AcqRel, Acquire) {
                        Ok(_) => return Ok(Permit { epoch }),
                        Err(actual) => cur = actual,
                    }
                }
            }
        }
    }

    #[inline]
    pub fn acquire(&self) -> Result<Permit, Rejected> {
        let cur = self.word.load(Acquire);
        if cur >> 62 == TAG_CLOSED {
            return Ok(Permit { epoch: epoch_of(cur) });
        }
        self.acquire_at(self.now_ns())
    }

    pub fn record_success(&self, p: Permit) {
        let mut cur = self.word.load(Acquire);
        loop {
            if epoch_of(cur) != p.epoch {
                return;
            }
            let payload = cur & PAYLOAD_MASK;
            let next = match cur >> 62 {
                TAG_CLOSED => pack(TAG_CLOSED, p.epoch, 0),
                TAG_HALF_OPEN => {
                    let (in_flight, successes) = (payload >> 16, payload & COUNT_MASK);
                    if successes + 1 >= self.config.success_threshold {
                        pack(TAG_CLOSED, next_epoch(p.epoch), 0)
                    } else {
                        half_open_word(p.epoch, in_flight.saturating_sub(1), successes + 1)
                    }
                }
                _ => cur,
            };
            if next == cur {
                return;
            }
            match self.word.compare_exchange(cur, next, AcqRel, Acquire) {
                Ok(_) => return,
                Err(actual) => cur = actual,
            }
        }
    }

    pub fn record_failure_at(&self, p: Permit, now_ns: u64) {
        let mut cur = self.word.load(Acquire);
        loop {
            if epoch_of(cur) != p.epoch {
                return;
            }
            let failures = cur & PAYLOAD_MASK;
            let swapped = match cur >> 62 {
                TAG_CLOSED if failures + 1 < self.config.failure_threshold => {
                    self.word.compare_exchange(cur, pack(TAG_CLOSED, p.epoch, failures + 1), AcqRel, Acquire)
                }
                TAG_CLOSED | TAG_HALF_OPEN => self.open_from(cur, now_ns),
                _ => return,
            };
            match swapped {
                Ok(_) => return,
                Err(actual) => cur = actual,
            }
        }
    }

    #[inline]
    pub fn record_failure(&self, p: Permit) {
        self.record_failure_at(p, self.now_ns())
    }

    #[inline]
    pub fn call<T, E>(&self, op: impl FnOnce() -> Result<T, E>) -> Result<Result<T, E>, Rejected> {
        let p = self.acquire()?;
        let result = op();
        if result.is_ok() {
            self.record_success(p)
        } else {
            self.record_failure(p)
        }
        Ok(result)
    }
}
