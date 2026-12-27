// Go side of the benchmark. It times sony/gobreaker on the workloads described in
// bench/README.md.
package main

import (
	"errors"
	"fmt"
	"sort"
	"sync"
	"time"

	"github.com/sony/gobreaker/v2"
)

const (
	samples        = 15
	calls          = 5_000_000
	threads        = 8
	callsPerThread = 1_000_000
	threshold      = 5
	// A run of failures no workload reaches. With several threads failing one call in ten,
	// five failures do line up in a row sooner or later, and a breaker that opened would
	// time rejections for the rest of the run.
	never      = 1_000_000_000
	outageRuns = 5
	outageNs   = 2_000_000_000
)

var errDown = errors.New("down")

var sink uint64

type guard interface {
	// call runs op under the breaker: 0 ok, 1 failed, 2 rejected.
	call(op func() (uint64, error)) (uint64, int)
}

type gobreakerGuard struct {
	cb *gobreaker.CircuitBreaker[uint64]
}

func (g gobreakerGuard) call(op func() (uint64, error)) (uint64, int) {
	v, err := g.cb.Execute(op)
	switch {
	case err == nil:
		return v, 0
	case errors.Is(err, errDown):
		return 0, 1
	default:
		return 0, 2
	}
}

type bare struct{}

func (bare) call(op func() (uint64, error)) (uint64, int) {
	v, err := op()
	if err != nil {
		return 0, 1
	}
	return v, 0
}

func newGobreaker(threshold uint32, cooldown time.Duration) gobreakerGuard {
	return gobreakerGuard{gobreaker.NewCircuitBreaker[uint64](gobreaker.Settings{
		MaxRequests: 1,
		Timeout:     cooldown,
		ReadyToTrip: func(c gobreaker.Counts) bool { return c.ConsecutiveFailures >= threshold },
	})}
}

// newGobreakerRate opens when half of at least 20 calls in a 10 second interval failed.
func newGobreakerRate() gobreakerGuard {
	return gobreakerGuard{gobreaker.NewCircuitBreaker[uint64](gobreaker.Settings{
		MaxRequests: 1,
		Interval:    10 * time.Second,
		Timeout:     time.Hour,
		ReadyToTrip: func(c gobreaker.Counts) bool { return c.Requests >= 20 && c.TotalFailures*2 >= c.Requests },
	})}
}

func trip(g guard) {
	for i := 0; i < threshold; i++ {
		g.call(func() (uint64, error) { return 0, errDown })
	}
}

func run(g gobreakerGuard, n uint64, flaky bool) uint64 {
	var acc uint64
	for i := uint64(0); i < n; i++ {
		v, _ := g.call(func() (uint64, error) {
			if flaky && i%10 == 9 {
				return 0, errDown
			}
			return i, nil
		})
		acc += v
	}
	return acc
}

func report(name, workload string, n int, took []int64, total uint64) {
	sort.Slice(took, func(i, j int) bool { return took[i] < took[j] })
	ps := uint64(took[len(took)/2]) * 1000 / total
	fmt.Printf("%s\t%s\t%d\t%d.%03d\n", name, workload, n, ps/1000, ps%1000)
}

func bench(workload string, g gobreakerGuard, flaky, open bool) {
	if open {
		trip(g)
	}
	sink += run(g, calls/10, flaky)
	took := make([]int64, 0, samples)
	for s := 0; s < samples; s++ {
		start := time.Now()
		sink += run(g, calls, flaky)
		took = append(took, time.Since(start).Nanoseconds())
	}
	report("gobreaker", workload, 1, took, calls)
}

func benchShared(workload string, g gobreakerGuard, flaky, open bool) {
	if open {
		trip(g)
	}
	took := make([]int64, 0, samples)
	for s := 0; s < samples; s++ {
		var wg sync.WaitGroup
		start := time.Now()
		for t := 0; t < threads; t++ {
			wg.Add(1)
			go func() {
				defer wg.Done()
				run(g, callsPerThread, flaky)
			}()
		}
		wg.Wait()
		took = append(took, time.Since(start).Nanoseconds())
	}
	report("gobreaker", workload, threads, took, callsPerThread*threads)
}

// fnv1a is seeded so that no compiler can hoist it out of the request loop.
func fnv1a(buf *[256]byte, seed uint64) uint64 {
	hash := uint64(0xcbf29ce484222325) ^ seed
	for _, b := range buf {
		hash = (hash ^ uint64(b)) * 0x00000100000001b3
	}
	return hash
}

// dependency hashes 256 bytes, and is down for the last 20 ms of every 100 ms.
func dependency(buf *[256]byte, nowNs int64) (uint64, error) {
	hash := fnv1a(buf, uint64(nowNs))
	if (nowNs/1_000_000)%100 >= 80 {
		return 0, errDown
	}
	return hash, nil
}

func outage(name string, g guard) {
	base := time.Now()
	var wg sync.WaitGroup
	var mu sync.Mutex
	var ok, failed, rejected uint64
	for t := 0; t < threads; t++ {
		wg.Add(1)
		go func(t int) {
			defer wg.Done()
			var buf [256]byte
			for i := range buf {
				buf[i] = byte(t + 1)
			}
			var counts [3]uint64
			var acc uint64
			for {
				now := time.Since(base).Nanoseconds()
				if now >= outageNs {
					break
				}
				v, kind := g.call(func() (uint64, error) { return dependency(&buf, now) })
				counts[kind]++
				acc += v
			}
			mu.Lock()
			ok, failed, rejected = ok+counts[0], failed+counts[1], rejected+counts[2]
			sink += acc
			mu.Unlock()
		}(t)
	}
	wg.Wait()
	fmt.Printf("%s\toutage\t%d\t%d\t%d\t%d\n", name, threads, ok, failed, rejected)
}

func main() {
	bench("closed", newGobreaker(threshold, time.Hour), false, false)
	bench("flaky", newGobreaker(threshold, time.Hour), true, false)
	bench("open", newGobreaker(threshold, time.Hour), false, true)
	benchShared("closed", newGobreaker(threshold, time.Hour), false, false)
	benchShared("flaky", newGobreaker(never, time.Hour), true, false)
	benchShared("open", newGobreaker(threshold, time.Hour), false, true)
	bench("rate", newGobreakerRate(), true, false)
	benchShared("rate", newGobreakerRate(), true, false)
	for r := 0; r < outageRuns; r++ {
		outage("gobreaker", newGobreaker(threshold, time.Millisecond))
		outage("go-none", bare{})
	}
}
