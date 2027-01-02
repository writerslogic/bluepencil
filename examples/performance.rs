//! Measures equivalent fresh and retained analysis with the same input, configuration, and edits.
use bluepencil::{AnalysisConfig, AnalysisEngine, CancellationToken, Diagnostic, Format, Lexicons, Span};
use serde_json::json;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Barrier;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

#[path = "performance/replay.rs"]
mod replay;

struct CountingAllocator;

static ALLOCATED: AtomicU64 = AtomicU64::new(0);
static ALLOCATION_CALLS: AtomicU64 = AtomicU64::new(0);

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

// SAFETY: All operations forward the caller's exact layout and pointer to System.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: The caller supplies the valid allocation layout required by GlobalAlloc.
        let memory = unsafe { System.alloc(layout) };
        if !memory.is_null() {
            ALLOCATED.fetch_add(layout.size() as u64, Relaxed);
            ALLOCATION_CALLS.fetch_add(1, Relaxed);
        }
        memory
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: The caller supplies the valid allocation layout required by GlobalAlloc.
        let memory = unsafe { System.alloc_zeroed(layout) };
        if !memory.is_null() {
            ALLOCATED.fetch_add(layout.size() as u64, Relaxed);
            ALLOCATION_CALLS.fetch_add(1, Relaxed);
        }
        memory
    }

    unsafe fn realloc(&self, pointer: *mut u8, old: Layout, size: usize) -> *mut u8 {
        // SAFETY: System allocated the pointer with old, and the caller provides a valid new size.
        let memory = unsafe { System.realloc(pointer, old, size) };
        if !memory.is_null() {
            ALLOCATED.fetch_add(size as u64, Relaxed);
            ALLOCATION_CALLS.fetch_add(1, Relaxed);
        }
        memory
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: System allocated the pointer with the layout supplied by the caller.
        unsafe { System.dealloc(pointer, layout) };
    }
}

fn drain(engine: &mut AnalysisEngine, start: Instant) -> Option<f64> {
    let mut first = None;
    while engine.pending() > 0 {
        let delta = engine.advance(16, &CancellationToken::default());
        assert!(!delta.resource_limited, "the configured retained-memory budget was reached");
        if first.is_none() && !delta.added.is_empty() {
            first = Some(ms(start.elapsed()));
        }
    }
    first
}

fn percentiles(mut values: Vec<f64>) -> serde_json::Value {
    values.sort_by(f64::total_cmp);
    let at = |p: f64| values.get((values.len().saturating_sub(1) as f64 * p).ceil() as usize);
    json!({"count":values.len(),"p50_ms":at(0.50),"p95_ms":at(0.95),"p99_ms":at(0.99)})
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

fn session(source: String, config: AnalysisConfig) -> AnalysisEngine {
    AnalysisEngine::new("measurement", source, Format::Plain, config, Lexicons::shared()).unwrap()
}

fn cancellation(source: &str, trials: usize) -> Vec<f64> {
    let mut latencies = Vec::new();
    for _ in 0..trials {
        let mut engine = session(
            source.to_owned(),
            AnalysisConfig { diagnostics: vec![Diagnostic::Echoes], include_names: true, ..Default::default() },
        );
        let token = CancellationToken::default();
        let worker_token = token.clone();
        let ready = Barrier::new(2);
        let latency = std::thread::scope(|scope| {
            let ready = &ready;
            let worker = scope.spawn(move || {
                ready.wait();
                let delta = engine.advance(usize::MAX, &worker_token);
                (Instant::now(), delta.cancelled)
            });
            ready.wait();
            std::thread::sleep(Duration::from_millis(1));
            let now = Instant::now();
            token.cancel();
            let (stopped, cancelled) = worker.join().unwrap();
            cancelled.then(|| ms(stopped.saturating_duration_since(now)))
        });
        latencies.extend(latency);
    }
    latencies
}

fn main() {
    let mut args = std::env::args().skip(1).peekable();
    if args.peek().is_some_and(|argument| argument == "--agreement-replay") {
        args.next();
        replay::run(args);
        return;
    }
    let words = args.next().map_or(100_000, |s| s.parse::<usize>().expect("word count"));
    let edits = args.next().map_or(20, |s| s.parse::<usize>().expect("edit count"));
    let passes = args.next().map_or(5, |s| s.parse::<usize>().expect("full passes"));
    let mode = args.next().unwrap_or_else(|| "retained".into());
    assert!(words > 0 && edits > 0 && passes > 0 && matches!(mode.as_str(), "fresh" | "retained"));
    let mut source = match std::env::var_os("BLUEPENCIL_BENCH_SOURCE") {
        Some(path) => std::fs::read_to_string(path).expect("UTF-8 corpus"),
        None => {
            let sentence = "She moved very slowly beneath the window. The lantern was quietly extinguished. ";
            format!("{}\n\n", sentence.repeat(32)).repeat(words.div_ceil(sentence.split_whitespace().count() * 32))
        }
    };
    let at = source.find("slowly").expect("benchmark corpus has an edit anchor");
    let config = AnalysisConfig {
        extract_evidence: std::env::var_os("BLUEPENCIL_BENCH_WITHOUT_EXTRACTION").is_none(),
        ..Default::default()
    };
    let mut full = Vec::new();
    let mut initial_queue = 0;
    let mut first = Vec::new();
    let mut retained = None;
    let initial_allocated = ALLOCATED.load(Relaxed);
    for pass in 0..passes {
        let start = Instant::now();
        let mut engine = session(source.clone(), config.clone());
        initial_queue = initial_queue.max(engine.pending());
        first.extend(drain(&mut engine, start));
        std::hint::black_box(engine.measurements(true));
        full.push(ms(start.elapsed()));
        if pass + 1 == passes && mode == "retained" {
            retained = Some(engine);
        }
    }
    let full_allocations = ALLOCATED.load(Relaxed) - initial_allocated;
    let before = retained.as_ref().map(|engine| engine.counters().clone());
    let mut submission = Vec::new();
    let mut edit_queue = 0;
    let mut useful = Vec::new();
    let mut complete = Vec::new();
    let mut unchanged = Vec::new();
    let mut last = None;
    let edit_allocated = ALLOCATED.load(Relaxed);

    for i in 0..edits {
        let replacement = if i % 2 == 0 { "calmly" } else { "slowly" };
        source.replace_range(at..at + 6, replacement);
        let start = Instant::now();
        let mut fresh;
        let engine = if let Some(engine) = &mut retained {
            engine.replace(engine.revision(), Span::new(at, at + 6), replacement).unwrap();
            engine
        } else {
            fresh = session(source.clone(), config.clone());
            &mut fresh
        };
        submission.push(ms(start.elapsed()));
        edit_queue = edit_queue.max(engine.pending());
        useful.extend(drain(engine, start));
        let measurements = std::hint::black_box(engine.measurements(true));
        complete.push(ms(start.elapsed()));
        if mode == "retained" {
            let same = Instant::now();
            engine.replace(engine.revision(), Span::new(0, 0), "").unwrap();
            unchanged.push(ms(same.elapsed()));
        }
        last = Some((measurements.counts.words, engine.retained_bytes(), engine.counters().clone()));
    }
    let edit_allocations = ALLOCATED.load(Relaxed) - edit_allocated;
    let (words, retained_bytes, after) = last.unwrap();
    let peak_rss_kib = std::fs::read_to_string("/proc/self/status").ok().and_then(|s| {
        s.lines()
            .find(|line| line.starts_with("VmHWM:"))
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|s| s.parse::<usize>().ok())
    });
    drop(retained);
    let cancel = if mode == "retained" { cancellation(&source, passes) } else { Vec::new() };
    let throughput = words as f64 / (full.iter().sum::<f64>() / full.len() as f64 / 1000.0);
    println!(
        "{}",
        json!({
            "mode":mode,"words":words,"edits":edits,"full":percentiles(full),"first_useful":percentiles(first),
            "submission":percentiles(submission),"localized_useful":percentiles(useful),"incremental_complete":percentiles(complete),
            "unchanged":percentiles(unchanged),"cancellation":percentiles(cancel),"words_per_second":throughput,
            "retained_bytes_estimate":retained_bytes,"peak_rss_kib":peak_rss_kib,
            "peak_pending_after_submission":{"initial":initial_queue,"edit":edit_queue},
            "allocation_volume_bytes":{"full_trials":full_allocations,"edit_trials":edit_allocations},
            "work_before_edits":before,"work_after_edits":after,
        })
    );
}
