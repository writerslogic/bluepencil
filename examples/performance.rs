//! Deferred measurement harness. Run with --release; use heaptrack for native allocations.
use bluepencil::{AnalysisConfig, AnalysisEngine, CancellationToken, Format, Lexicons, Span};
use serde_json::json;
use std::time::{Duration, Instant};

fn drain(engine: &mut AnalysisEngine) {
    while engine.pending() > 0 {
        let delta = engine.advance(64, &CancellationToken::default());
        assert!(!delta.resource_limited, "increase the explicit memory budget before measuring this workload");
    }
}
fn percentiles(mut values: Vec<f64>) -> serde_json::Value {
    values.sort_by(f64::total_cmp);
    let at = |p: f64| values[((values.len() - 1) as f64 * p).ceil() as usize];
    json!({"p50_ms":at(0.50),"p95_ms":at(0.95),"p99_ms":at(0.99)})
}
fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let words: usize = args.first().map_or(100_000, |s| s.parse().expect("word count"));
    let edits: usize = args.get(1).map_or(100, |s| s.parse().expect("edit count"));
    let passes: usize = args.get(2).map_or(5, |s| s.parse().expect("full passes"));
    assert!(edits > 0 && passes > 0);
    let sentence = "She moved very slowly beneath the window. The lantern was quietly extinguished. ";
    let paragraph = format!("{}\n\n", sentence.repeat(32));
    let source = paragraph.repeat(words.div_ceil(sentence.split_whitespace().count() * 32));
    let lex = Lexicons::shared();
    let mut full = Vec::new();
    let mut first = Vec::new();
    let mut retained = None;
    for _ in 0..passes {
        let start = Instant::now();
        let mut engine =
            AnalysisEngine::new("measurement", source.clone(), Format::Plain, AnalysisConfig::default(), lex.clone())
                .unwrap();
        engine.advance(1, &CancellationToken::default());
        first.push(ms(start.elapsed()));
        drain(&mut engine);
        let _ = engine.measurements(true);
        full.push(ms(start.elapsed()));
        retained = Some(engine);
    }
    let mut engine = retained.unwrap();
    let mut submission = Vec::new();
    let mut useful = Vec::new();
    let mut incremental = Vec::new();
    let mut unchanged = Vec::new();
    let before = serde_json::to_value(engine.counters()).unwrap();
    for i in 0..edits {
        let start = Instant::now();
        let word = if i % 2 == 0 { "slowly" } else { "calmly" };
        let replacement = if i % 2 == 0 { "calmly" } else { "slowly" };
        let at = engine.document().source.find(word).unwrap();
        engine.replace(engine.revision(), Span::new(at, at + word.len()), replacement).unwrap();
        submission.push(ms(start.elapsed()));
        engine.advance(1, &CancellationToken::default());
        useful.push(ms(start.elapsed()));
        drain(&mut engine);
        let _ = engine.measurements(true);
        incremental.push(ms(start.elapsed()));
        let same = Instant::now();
        engine.replace(engine.revision(), Span::new(0, 0), "").unwrap();
        unchanged.push(ms(same.elapsed()));
    }
    let peak_rss_kib = std::fs::read_to_string("/proc/self/status").ok().and_then(|s| {
        s.lines()
            .find(|line| line.starts_with("VmHWM:"))
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|s| s.parse::<usize>().ok())
    });
    println!(
        "{}",
        json!({
            "words":engine.document().word_count(),"edits":edits,"full":percentiles(full.clone()),
            "first_useful":percentiles(first),"submission":percentiles(submission),"localized_useful":percentiles(useful),
            "incremental_complete":percentiles(incremental),"unchanged":percentiles(unchanged),
            "words_per_second":engine.document().word_count() as f64/(full.iter().sum::<f64>()/full.len() as f64/1000.0),
            "retained_bytes_estimate":engine.retained_bytes(),"peak_rss_kib":peak_rss_kib,
            "allocation_volume_bytes":null,"allocation_measurement":"heaptrack target/release/examples/performance <words> <edits> <passes>",
            "work_before_edits":before,"work_after_edits":engine.counters(),
        })
    );
}
