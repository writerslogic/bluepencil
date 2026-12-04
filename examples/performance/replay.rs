use super::{ALLOCATED, ALLOCATION_CALLS, drain, ms, percentiles};
use bluepencil::engine::TrackedFinding;
use bluepencil::{
    AgreementStrategy, AnalysisConfig, AnalysisDelta, AnalysisEngine, CancellationToken, Depth, Diagnostic, Document,
    Format, Lexicons, Span,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Barrier;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

type Edit = (Span, String);
type Reading = (Span, Option<Span>, String);

fn tape(initial: &str, rounds: usize, format: Format) -> Vec<Edit> {
    let doc = Document::mechanical("source", initial, format);
    let sites: Vec<_> = doc
        .paragraphs
        .iter()
        .flat_map(|p| p.sentences.iter().filter_map(|s| s.words.get(2).map(|w| (p.span, w.span))))
        .collect();
    assert!(!sites.is_empty(), "replay requires prose");
    let mut tape = Vec::new();
    let mut seed = 20261201_u64;
    for round in 0..rounds {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let (p, w) = sites[(seed >> 32) as usize % sites.len()];
        let old = w.slice(initial);
        let mut add_pair = |span: Span, text: &str| {
            tape.push((span, text.to_owned()));
            tape.push((Span::new(span.start, span.start + text.len()), span.slice(initial).to_owned()));
        };
        match round % 8 {
            0 => {
                tape.extend([
                    (w, "w".into()),
                    (Span::new(w.start + 1, w.start + 1), "as".into()),
                    (Span::new(w.start, w.start + 3), old.to_owned()),
                ]);
            }
            1 => add_pair(w, "were"),
            2 => add_pair(w, "café"),
            3 => add_pair(Span::new(w.start, w.start), "\n\n"),
            4 => add_pair(Span::new(p.start, p.start), "“Two paragraphs of dialogue.\n\n"),
            5 => {
                add_pair(Span::new(p.end, p.end), "\n\nThe keys by the cabin is missing.\n\n\"I was here,\" she said.")
            }
            6 => add_pair(w, ""),
            _ => add_pair(w, if old == "them" { "him" } else { "them" }),
        }
    }
    tape
}

fn cumulative_tape(initial: &str, rounds: usize, format: Format) -> Vec<Edit> {
    let doc = Document::mechanical("source", initial, format);
    let anchors: Vec<_> = doc.paragraphs.iter().filter_map(|p| p.sentences.first()?.words.get(2)).collect();
    let rounds = rounds.min(anchors.len());
    assert!(rounds > 0, "replay requires prose");
    let mut edits = Vec::new();
    let mut shift = 0;
    for i in 0..rounds {
        let word = anchors[i * anchors.len() / rounds];
        let span = shifted(word.span, shift);
        let replacement = match i % 6 {
            0 => "a café",
            1 => "were",
            2 => "\n\n“During the winter.\n\nThe keys, along with the map, was missing.”\n\n",
            3 => "",
            4 => "\n\nWhy is the doors locked?\n\n",
            _ => "\n\nShe watch him.\n\n",
        };
        edits.push((span, replacement.to_owned()));
        shift += replacement.len() as isize - span.len() as isize;
        if let Some(at) = replacement.find("keys") {
            edits.push((Span::new(span.start + at, span.start + at + 4), "key".to_owned()));
            shift -= 1;
        }
    }
    edits
}

fn new_engine(s: &str, format: Format, config: &AnalysisConfig) -> AnalysisEngine {
    AnalysisEngine::new("replay", s, format, config.clone(), Lexicons::shared()).unwrap()
}

fn semantic(f: &TrackedFinding) -> Reading {
    (f.finding.span, f.related, f.replacement.clone().unwrap())
}

fn snapshot(e: &AnalysisEngine) -> BTreeSet<Reading> {
    e.findings(None).iter().map(semantic).collect()
}

fn shifted(span: Span, offset: isize) -> Span {
    Span::new(span.start.wrapping_add_signed(offset), span.end.wrapping_add_signed(offset))
}

fn update(state: &mut BTreeMap<u64, TrackedFinding>, delta: &AnalysisDelta) {
    for id in &delta.removed {
        assert!(state.remove(id).is_some(), "unknown removed finding {id}");
    }
    for finding in state.values_mut() {
        if let Some(moved) = delta.relocated.iter().find(|item| item.owner == finding.owner) {
            let distance = moved.to as isize - moved.from as isize;
            finding.finding.span = shifted(finding.finding.span, distance);
            finding.related = finding.related.map(|span| shifted(span, distance));
        }
    }
    for finding in &delta.added {
        assert!(state.insert(finding.id, finding.clone()).is_none(), "duplicate finding {}", finding.id);
    }
}

fn verify(initial: &str, format: Format, tape: &[Edit], config: &AnalysisConfig) -> serde_json::Value {
    let mut source = initial.to_owned();
    let mut session = new_engine(initial, format, config);
    let mut memo = new_engine(initial, format, config);
    let start = Instant::now();
    drain(&mut session, start);
    drain(&mut memo, start);
    let mut state: BTreeMap<_, _> = session.findings(None).into_iter().map(|f| (f.id, f)).collect();
    let mut stale = 0;
    let mut rejected = 0;
    let cancel = CancellationToken::default();
    for (range, replacement) in tape {
        let whole = Span::new(0, source.len());
        source.replace_range(range.start..range.end, replacement);
        let previous = session.revision();
        let prior_finding = state.keys().next().copied();
        let delta = session.replace(previous, *range, replacement).unwrap();
        if let Some(id) = prior_finding.filter(|_| delta.revision != previous) {
            assert!(session.apply_agreement(previous, id).is_err());
            rejected += 1;
        }
        update(&mut state, &delta);
        let mut fresh = new_engine(&source, format, config);
        drain(&mut fresh, Instant::now());
        let expected = snapshot(&fresh);
        stale += state.values().filter(|f| !expected.contains(&semantic(f))).count();
        while session.pending() != 0 {
            let delta = session.advance(8, &cancel);
            update(&mut state, &delta);
            stale += delta.added.iter().filter(|f| !expected.contains(&semantic(f))).count();
        }
        memo.replace(memo.revision(), whole, &source).unwrap();
        drain(&mut memo, Instant::now());
        assert_eq!(snapshot(&memo), expected);
        assert_eq!(snapshot(&session), expected);
        let projected = state.values().map(semantic).collect();
        assert_eq!(expected, projected);
        for (span, subject, replacement) in &expected {
            assert!(source.get(span.start..span.end).is_some_and(|word| word != replacement));
            assert!(subject.is_some_and(|s| source.get(s.start..s.end).is_some()));
        }
        let retained = session.measurements(true);
        let full = fresh.measurements(true);
        assert_eq!(json!(retained.counts), json!(full.counts));
        assert_eq!(json!(retained.readability), json!(full.readability));
        assert_eq!(session.document().dialogue, fresh.document().dialogue);
    }
    assert_eq!(stale, 0);
    json!({"equal_fresh": tape.len(), "equal_memo": tape.len(), "stale_findings": stale, "obsolete_repairs_rejected": rejected})
}

fn cancellation(source: &str, format: Format, config: &AnalysisConfig) -> serde_json::Value {
    let mut latencies = Vec::new();
    for _ in 0..20 {
        let mut engine = new_engine(source, format, config);
        let token = CancellationToken::default();
        let worker = token.clone();
        let ready = Barrier::new(2);
        let sample = std::thread::scope(|scope| {
            let handle = scope.spawn(|| {
                engine.advance(1, &worker);
                ready.wait();
                let delta = engine.advance(usize::MAX, &worker);
                (Instant::now(), delta.cancelled)
            });
            ready.wait();
            let deadline = Instant::now() + Duration::from_micros(250);
            while Instant::now() < deadline {
                std::hint::spin_loop();
            }
            let canceled = Instant::now();
            token.cancel();
            let (stopped, honored) = handle.join().unwrap();
            honored.then(|| ms(stopped.saturating_duration_since(canceled)))
        });
        latencies.extend(sample);
    }
    percentiles(latencies)
}

pub(super) fn run(mut args: impl Iterator<Item = String>) {
    let path = args.next().expect("prose file");
    let format = Format::from_path(Path::new(&path));
    let initial = std::fs::read_to_string(&path).unwrap();
    let mode = args.next().expect("retained, memo, fresh, verify, or cancel");
    let rounds = args.next().map_or(64, |value| value.parse().expect("replay rounds"));
    let strategy = match args.next().as_deref() {
        Some("incumbent") => AgreementStrategy::Incumbent,
        Some("lattice") => AgreementStrategy::Lattice,
        Some("selective") => AgreementStrategy::Selective,
        Some("learned") => AgreementStrategy::Learned,
        Some("contextual") => AgreementStrategy::Contextual,
        Some("contextual-always") => AgreementStrategy::ContextualAlways,
        Some("contextual-structure") => AgreementStrategy::ContextualStructure,
        None => AgreementStrategy::default(),
        Some(_) => panic!("unknown agreement strategy"),
    };
    let cumulative = args.next().as_deref() == Some("cumulative");
    let defaults = AnalysisConfig::default();
    let config = AnalysisConfig {
        diagnostics: vec![Diagnostic::Agreement],
        depth: Depth::Local,
        extract_evidence: false,
        agreement_strategy: strategy,
        agreement_min_margin: args.next().map_or(defaults.agreement_min_margin, |value| value.parse().expect("margin")),
        ..defaults
    };
    if mode == "cancel" {
        println!("{}", cancellation(&initial, format, &config));
        return;
    }
    let tape = if cumulative { cumulative_tape(&initial, rounds, format) } else { tape(&initial, rounds, format) };
    let samples = tape.len();
    if mode == "verify" {
        println!("{}", verify(&initial, format, &tape, &config));
        return;
    }
    assert!(matches!(mode.as_str(), "retained" | "memo" | "fresh"));
    let mut source = initial.clone();
    let start = Instant::now();
    let mut engine = new_engine(&initial, format, &config);
    let parse_ms = ms(start.elapsed());
    drain(&mut engine, start);
    let initial_ms = ms(start.elapsed());
    let initial_model_calls = engine.counters().agreement_model_calls;
    let mut submission = Vec::with_capacity(samples);
    let mut complete = Vec::with_capacity(samples);
    let mut first_finding = Vec::with_capacity(samples);
    let mut rescanned = 0;
    let mut retokenized = 0;
    let mut analyzed = 0;
    let mut model_calls = 0;
    let mut text_bytes_moved = 0;
    let bytes_before = ALLOCATED.load(Relaxed);
    let calls_before = ALLOCATION_CALLS.load(Relaxed);
    for (span, replacement) in tape {
        let whole = Span::new(0, source.len());
        let bytes_shifted = if span.len() == replacement.len() { 0 } else { whole.end - span.end };
        source.replace_range(span.start..span.end, &replacement);
        let before = engine.counters().clone();
        let start = Instant::now();
        match mode.as_str() {
            "fresh" => engine = new_engine(&source, format, &config),
            "memo" => {
                engine.replace(engine.revision(), whole, &source).unwrap();
            }
            "retained" => {
                engine.replace(engine.revision(), span, &replacement).unwrap();
            }
            _ => unreachable!(),
        }
        submission.push(ms(start.elapsed()));
        first_finding.extend(drain(&mut engine, start));
        complete.push(ms(start.elapsed()));
        let work = engine.counters();
        let retained = usize::from(mode != "fresh");
        rescanned += work.rescanned_bytes - retained * before.rescanned_bytes;
        retokenized += work.retokenized_words - retained * before.retokenized_words;
        analyzed += work.agreement_words - retained * before.agreement_words;
        model_calls += work.agreement_model_calls - retained * before.agreement_model_calls;
        if format == Format::Plain {
            let rescanned = work.rescanned_bytes - retained * before.rescanned_bytes;
            text_bytes_moved += match mode.as_str() {
                "fresh" => 2 * source.len(),
                "memo" => 2 * source.len() + whole.end,
                _ if rescanned != 0 => {
                    2 * (replacement.len() + bytes_shifted) + rescanned + span.len() - replacement.len()
                }
                _ => 0,
            };
        }
    }
    let edit_bytes = ALLOCATED.load(Relaxed) - bytes_before;
    let edit_calls = ALLOCATION_CALLS.load(Relaxed) - calls_before;
    let peak = std::fs::read_to_string("/proc/self/status").ok().and_then(|s| {
        s.lines().find(|line| line.starts_with("VmHWM:"))?.split_whitespace().nth(1)?.parse::<usize>().ok()
    });
    println!(
        "{}",
        json!({
            "mode": mode, "strategy": strategy, "margin": config.agreement_min_margin, "cumulative": cumulative, "format": format,
            "edits": samples, "source_bytes": source.len(), "words": engine.document().word_count(),
            "initial_ms": initial_ms, "initial_analysis_ms": initial_ms - parse_ms, "initial_model_calls": initial_model_calls,
            "submission": percentiles(submission), "complete": percentiles(complete),
            "first_added_finding": percentiles(first_finding), "model_calls": model_calls,
            "rescanned_bytes": rescanned, "retokenized_words": retokenized, "analyzed_words": analyzed,
            "text_bytes_moved_estimate": (format == Format::Plain).then_some(text_bytes_moved),
            "allocation_volume_bytes": edit_bytes, "allocation_calls": edit_calls,
            "retained_bytes_estimate": engine.retained_bytes(), "peak_rss_kib": peak,
        })
    );
}
