use std::alloc::{GlobalAlloc, Layout};
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

#[path = "../src/shadow/dirty_ranges.rs"]
mod dirty_ranges;

#[cfg(windows)]
const ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;
#[cfg(not(windows))]
const ALLOCATOR: std::alloc::System = std::alloc::System;

struct CountedAllocator;

#[global_allocator]
static GLOBAL: CountedAllocator = CountedAllocator;
static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static REALLOCS: AtomicUsize = AtomicUsize::new(0);

// SAFETY: operations and their contracts are forwarded to the same allocator.
unsafe impl GlobalAlloc for CountedAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.load(Relaxed) {
            ALLOCS.fetch_add(1, Relaxed);
        }
        // SAFETY: the caller's allocation layout is forwarded unchanged.
        unsafe { ALLOCATOR.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if COUNTING.load(Relaxed) {
            ALLOCS.fetch_add(1, Relaxed);
        }
        // SAFETY: the caller's allocation layout is forwarded unchanged.
        unsafe { ALLOCATOR.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if COUNTING.load(Relaxed) {
            REALLOCS.fetch_add(1, Relaxed);
        }
        // SAFETY: the caller's contract is forwarded to the backing allocator.
        unsafe { ALLOCATOR.realloc(ptr, layout, size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the pointer and layout came from the same backing allocator.
        unsafe { ALLOCATOR.dealloc(ptr, layout) }
    }
}

type Ranges = Vec<(usize, usize)>;
type Join = fn(Ranges) -> Ranges;
const VARIANTS: [(&str, Join); 2] = [
    ("original", dirty_ranges::original),
    ("inplace", dirty_ranges::inplace),
];

fn copy_input(input: &Ranges) -> Ranges {
    let mut copy = Vec::with_capacity(input.capacity());
    copy.extend_from_slice(input);
    copy
}

fn allocation_probe(input: &Ranges, join: Join) -> [usize; 4] {
    let ranges = copy_input(input);
    ALLOCS.store(0, Relaxed);
    REALLOCS.store(0, Relaxed);
    COUNTING.store(true, Relaxed);
    let output = black_box(join(black_box(ranges)));
    COUNTING.store(false, Relaxed);
    [
        ALLOCS.load(Relaxed),
        REALLOCS.load(Relaxed),
        output.len(),
        output.capacity(),
    ]
}

fn time_batch(input: &Ranges, join: Join, batch: usize) -> u128 {
    let inputs: Vec<_> = (0..batch).map(|_| copy_input(input)).collect();
    let mut results = Vec::with_capacity(batch);
    let start = Instant::now();
    for ranges in inputs {
        results.push(black_box(join(black_box(ranges))));
    }
    let ns = start.elapsed().as_nanos();
    drop(black_box(results));
    ns
}

fn time_one(input: &Ranges, join: Join) -> u128 {
    let ranges = copy_input(input);
    let start = Instant::now();
    let result = black_box(join(black_box(ranges)));
    let ns = start.elapsed().as_nanos();
    drop(result);
    ns
}

fn main() {
    println!(
        "shape,n,mode,round,variant,batch,elapsed_ns,allocations,reallocations,input_capacity,output_len,output_capacity"
    );
    for n in [1, 8, 64, 512, 1024, 8192] {
        let batch = (8192 / n).clamp(8, 1024);
        for shape in ["reverse", "four_runs"] {
            let capacity = if shape == "four_runs" { n * 2 } else { n };
            let mut input = Vec::with_capacity(capacity);
            let range = |i: usize| (i * 4096, i * 4096 + if i % 3 == 0 { 8192 } else { 1024 });
            if shape == "reverse" {
                input.extend((0..n).rev().map(range));
            } else {
                for offset in (0..4).rev() {
                    input.extend((offset..n).step_by(4).map(range));
                }
            }
            assert_eq!(
                dirty_ranges::original(copy_input(&input)),
                dirty_ranges::inplace(copy_input(&input))
            );
            let probes = VARIANTS.map(|(_, join)| allocation_probe(&input, join));
            assert_eq!(probes[0][0], probes[1][0] + 1);
            assert_eq!(probes[0][1], probes[1][1]);
            for _ in 0..8 {
                for (_, join) in VARIANTS {
                    black_box(time_batch(&input, join, batch));
                }
            }
            for (mode, rounds, width) in [("batch", 61, batch), ("single", 241, 1)] {
                let mut samples = Vec::with_capacity(rounds * 2);
                for round in 0..rounds {
                    // Alternate A/B and B/A; output is kept outside timed iterations.
                    for index in [round % 2, 1 - round % 2] {
                        let (variant, join) = VARIANTS[index];
                        let elapsed = if width == 1 {
                            time_one(&input, join)
                        } else {
                            time_batch(&input, join, width)
                        };
                        samples.push((round, index, variant, elapsed));
                    }
                }
                for (round, index, variant, elapsed) in samples {
                    let [allocs, reallocs, len, capacity] = probes[index];
                    println!(
                        "{shape},{n},{mode},{round},{variant},{width},{elapsed},{allocs},{reallocs},{},{len},{capacity}",
                        input.capacity()
                    );
                }
            }
        }
    }
}
