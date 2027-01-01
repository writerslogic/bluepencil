use std::ops::RangeInclusive;

use anyhow::Result;
use bluepencil::analysis::readability::Availability;
use bluepencil::analysis::{
    adverbs, cliches, echoes, filter_words, hedges, nominalization, passive, rhythm, starters, tics,
};
use bluepencil::{Document, Finding};
use schemars::JsonSchema;
use serde::Serialize;

use super::report::{Metrics, measure};
use crate::cli::CheckArgs;
use crate::context::Context;
use crate::exit::Status;
use crate::gitdiff;
use crate::output::json;
use bluepencil::config::{Check, Severity};

/// Rules that only make sense over the whole document -- there's no way to attribute
/// a Flesch-Kincaid grade or a dialogue ratio to a handful of changed lines without
/// distorting what the number means. `--since` skips these rather than silently
/// evaluating them against the whole file under a name that implies otherwise.
const NOT_LINE_SCOPED: &[&str] = &["overused", "grade", "mattr", "dialogue_ratio"];

#[derive(Serialize, JsonSchema)]
pub struct Violation {
    file: String,
    rule: &'static str,
    limit: f64,
    actual: f64,
    severity: Severity,
}

#[derive(Serialize, JsonSchema)]
pub struct CheckOutput {
    pub passed: bool,
    pub violations: Vec<Violation>,
    /// Configured limits that could not be measured for every input.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unassessed: Vec<&'static str>,
    /// Files with a grade limit and too little prose to calculate one.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub insufficient_grade_samples: Vec<String>,
}

pub fn run(ctx: &Context, args: &CheckArgs) -> Result<Status> {
    let docs = ctx.chaptered_documents(&args.input)?;
    let limits = &ctx.config.check;
    let mut violations = Vec::new();
    let mut unassessed = Vec::new();
    let mut insufficient_grade_samples = Vec::new();

    for doc in &docs {
        match &args.since {
            Some(since) => {
                let ranges = gitdiff::changed_lines(since, &doc.name)?;
                if !ranges.is_empty() {
                    evaluate_scoped(ctx, doc, &ranges, &mut violations, &mut unassessed);
                }
            }
            None => {
                let m = measure(ctx, std::slice::from_ref(doc), &doc.name);
                if limits.max_grade.is_some() && m.readability_availability == Availability::InsufficientSample {
                    insufficient_grade_samples.push(doc.name.clone());
                }
                evaluate(limits, &m, &mut violations, &mut unassessed);
            }
        }
    }
    let failed = violations.iter().any(|v| v.severity == Severity::Error);
    let status = if failed { Status::Failed } else { Status::Ok };

    if ctx.json {
        json::print(&CheckOutput { passed: !failed, violations, unassessed, insufficient_grade_samples })?;
        return Ok(status);
    }
    if violations.is_empty() && !unassessed.is_empty() {
        println!("No assessed limits failed ({} files).", docs.len());
    } else if violations.is_empty() {
        println!("All checks passed ({} files).", docs.len());
    } else {
        for v in &violations {
            let tag = match v.severity {
                Severity::Error => "error",
                Severity::Warn => "warn",
            };
            println!("{}: [{tag}] {} is {} (limit {})", v.file, v.rule, trim(v.actual), trim(v.limit));
        }
        let (errors, warnings) = (
            violations.iter().filter(|v| v.severity == Severity::Error).count(),
            violations.iter().filter(|v| v.severity == Severity::Warn).count(),
        );
        println!("\n{errors} error(s), {warnings} warning(s).");
    }
    if !insufficient_grade_samples.is_empty() {
        println!("Insufficient sample for a grade in {}.", insufficient_grade_samples.join(", "));
    }
    if !unassessed.is_empty() && (insufficient_grade_samples.is_empty() || unassessed.len() > 1) {
        println!("Could not assess {} for every input.", unassessed.join(", "));
    }
    if args.since.is_some() {
        println!("(--since: skipped whole-document rules: {})", NOT_LINE_SCOPED.join(", "));
    }
    Ok(status)
}

fn trim(v: f64) -> String {
    if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v:.2}") }
}

/// The `Metrics` field the limit named `key` reads.
fn metric(key: &str) -> &str {
    match key {
        "sentence_words" => "sentence_lengths",
        "grade" => "readability",
        "mattr" => "diversity",
        "dialogue_ratio" => "dialogue",
        other => other,
    }
}

/// Whether the limit named `key` reads a metric in `unmeasured`, noting it in `unassessed` once.
fn skips(unmeasured: &[&str], key: &'static str, unassessed: &mut Vec<&'static str>) -> bool {
    let skip = unmeasured.contains(&metric(key));
    if skip && !unassessed.contains(&key) {
        unassessed.push(key);
    }
    skip
}

fn evaluate(c: &Check, m: &Metrics, out: &mut Vec<Violation>, unassessed: &mut Vec<&'static str>) {
    let mut max = |key: &'static str, rule: &'static str, limit: Option<f64>, actual: f64| {
        if let Some(limit) = limit
            && !skips(&m.unassessed, key, unassessed)
            && actual > limit
        {
            out.push(Violation { file: m.name.clone(), rule, limit, actual, severity: c.severity_of(key) });
        }
    };
    max("echoes", "echoes per 1k words", c.max_echoes_per_1k, m.per_1k(m.echoes));
    max("adverbs", "adverbs per 1k words", c.max_adverbs_per_1k, m.per_1k(m.adverbs));
    max("filter", "filter words per 1k words", c.max_filter_per_1k, m.per_1k(m.filter));
    max("hedges", "hedges per 1k words", c.max_hedges_per_1k, m.per_1k(m.hedges));
    max("tics", "tics per 1k words", c.max_tics_per_1k, m.per_1k(m.tics));
    max("passive", "passive per 1k words", c.max_passive_per_1k, m.per_1k(m.passive));
    max("nominal", "nominalizations per 1k words", c.max_nominal_per_1k, m.per_1k(m.nominal));
    max("overused", "overused words", c.max_overused.map(|v| v as f64), m.overused as f64);
    max("cliches", "cliches", c.max_cliches.map(|v| v as f64), m.cliches as f64);
    max(
        "repeated_starter_runs",
        "repeated opener runs",
        c.max_repeated_starter_runs.map(|v| v as f64),
        m.repeated_starter_runs as f64,
    );
    max("monotonous_runs", "monotonous runs", c.max_monotonous_runs.map(|v| v as f64), m.monotonous_runs as f64);
    max(
        "sentence_words",
        "longest sentence (words)",
        c.max_sentence_words.map(|v| v as f64),
        m.sentence_lengths.max as f64,
    );
    max("grade", "Flesch-Kincaid grade", c.max_grade, m.readability.flesch_kincaid_grade);
    max("dialogue_ratio", "dialogue ratio", c.max_dialogue_ratio, m.dialogue.ratio);

    let mut min = |key: &'static str, rule: &'static str, limit: Option<f64>, actual: f64| {
        if let Some(limit) = limit
            && !skips(&m.unassessed, key, unassessed)
            && actual < limit
        {
            out.push(Violation { file: m.name.clone(), rule, limit, actual, severity: c.severity_of(key) });
        }
    };
    min("mattr", "MATTR", c.min_mattr, m.diversity.mattr);
    min("dialogue_ratio", "dialogue ratio", c.min_dialogue_ratio, m.dialogue.ratio);
}

fn in_ranges(ranges: &[RangeInclusive<usize>], line: usize) -> bool {
    ranges.iter().any(|r| r.contains(&line))
}

/// Evaluates only the rules whose findings carry a location, counted against the word
/// count of the changed lines rather than the whole file so the rate isn't diluted by
/// everything the diff didn't touch. See `NOT_LINE_SCOPED` for what's excluded.
fn evaluate_scoped(
    ctx: &Context,
    doc: &Document,
    ranges: &[RangeInclusive<usize>],
    out: &mut Vec<Violation>,
    unassessed: &mut Vec<&'static str>,
) {
    let unmeasured = super::report::unassessed(ctx, std::slice::from_ref(doc));
    let c = &ctx.config.check;
    let lex = &ctx.lexicons;
    let cfg = &ctx.config;
    let dismissed = ctx.dismissals.within(doc);
    let scoped_count = |findings: &[Finding]| {
        findings
            .iter()
            .filter(|f| in_ranges(ranges, doc.position(f.span.start).line) && !dismissed.covers(f.rule, f.span))
            .count()
    };

    let total = doc.words().filter(|w| in_ranges(ranges, doc.position(w.span.start).line)).count().max(1);
    let per_1k = |n: usize| n as f64 / total as f64 * 1000.0;

    let mut max = |key: &'static str, rule: &'static str, limit: Option<f64>, actual: f64| {
        if let Some(limit) = limit
            && !skips(&unmeasured, key, unassessed)
            && actual > limit
        {
            out.push(Violation { file: doc.name.clone(), rule, limit, actual, severity: c.severity_of(key) });
        }
    };

    let echo_findings =
        if unmeasured.contains(&"echoes") { Vec::new() } else { echoes::configured(doc, lex, &ctx.analysis) };
    let echo_count = echo_findings
        .iter()
        .filter(|e| in_ranges(ranges, doc.position(e.second.start).line) && !dismissed.covers("echo", e.second))
        .count();
    max("echoes", "echoes per 1k words (changed lines)", c.max_echoes_per_1k, per_1k(echo_count));
    max(
        "adverbs",
        "adverbs per 1k words (changed lines)",
        c.max_adverbs_per_1k,
        per_1k(scoped_count(&adverbs::find(doc, lex))),
    );
    max(
        "filter",
        "filter words per 1k words (changed lines)",
        c.max_filter_per_1k,
        per_1k(scoped_count(&filter_words::find(doc, lex))),
    );
    max(
        "hedges",
        "hedges per 1k words (changed lines)",
        c.max_hedges_per_1k,
        per_1k(scoped_count(&hedges::find(doc, lex))),
    );
    max("tics", "tics per 1k words (changed lines)", c.max_tics_per_1k, per_1k(scoped_count(&tics::find(doc, lex))));
    max(
        "passive",
        "passive per 1k words (changed lines)",
        c.max_passive_per_1k,
        per_1k(scoped_count(&passive::find(doc, lex))),
    );
    max(
        "nominal",
        "nominalizations per 1k words (changed lines)",
        c.max_nominal_per_1k,
        per_1k(scoped_count(&nominalization::find(doc, lex))),
    );
    max(
        "cliches",
        "cliches (changed lines)",
        c.max_cliches.map(|v| v as f64),
        scoped_count(&cliches::find(doc, lex)) as f64,
    );

    let starters = starters::starters(doc, cfg.starters.run);
    max(
        "repeated_starter_runs",
        "repeated opener runs (changed lines)",
        c.max_repeated_starter_runs.map(|v| v as f64),
        scoped_count(&starters.findings) as f64,
    );

    let rh = rhythm::rhythm(doc, cfg.rhythm.run, cfg.rhythm.tolerance, cfg.rhythm.long);
    let monotony: Vec<Finding> = rh.findings.iter().filter(|f| f.rule == "monotony").cloned().collect();
    max(
        "monotonous_runs",
        "monotonous runs (changed lines)",
        c.max_monotonous_runs.map(|v| v as f64),
        scoped_count(&monotony) as f64,
    );

    let longest_in_range = doc
        .sentences()
        .filter(|s| in_ranges(ranges, doc.position(s.span.start).line))
        .map(|s| s.words.len())
        .max()
        .unwrap_or(0);
    max(
        "sentence_words",
        "longest sentence in changed lines (words)",
        c.max_sentence_words.map(|v| v as f64),
        longest_in_range as f64,
    );
}
