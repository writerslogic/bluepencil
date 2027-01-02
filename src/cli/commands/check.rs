use std::cell::LazyCell;
use std::ops::RangeInclusive;

use anyhow::Result;
use bluepencil::analysis::{dialogue, diversity, echoes, overuse, rhythm, starters, style};
use bluepencil::config::Severity;
use bluepencil::stats::per_thousand;
use bluepencil::{Diagnostic, Document, Finding, Span};
use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::CheckArgs;
use crate::context::Context;
use crate::exit::Status;
use crate::output::{json, write_stdout};

/// Rules that only make sense over the whole document -- there's no way to attribute
/// a Flesch-Kincaid grade or a dialogue ratio to a handful of changed lines without
/// distorting what the number means. `--since` skips these rather than silently
/// evaluating them against the whole file under a name that implies otherwise.
const NOT_LINE_SCOPED: &[&str] = &["overused", "grade", "mattr", "dialogue_ratio"];

#[derive(Serialize, JsonSchema)]
pub struct Violation {
    file: String,
    rule: String,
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
    let limits = &ctx.config.check;
    let scoped = args.since.is_some();
    let styles: Vec<_> = [
        (Diagnostic::Adverbs, limits.max_adverbs_per_1k.is_some()),
        (Diagnostic::Filter, limits.max_filter_per_1k.is_some()),
        (Diagnostic::Hedges, limits.max_hedges_per_1k.is_some()),
        (Diagnostic::Cliches, limits.max_cliches.is_some()),
        (Diagnostic::Tics, limits.max_tics_per_1k.is_some()),
        (Diagnostic::Passive, limits.max_passive_per_1k.is_some()),
        (Diagnostic::Nominalizations, limits.max_nominal_per_1k.is_some()),
    ]
    .into_iter()
    .filter_map(|(diagnostic, requested)| (requested && ctx.analysis.supports(diagnostic)).then_some(diagnostic))
    .collect();
    let needs_dialogue = !scoped
        && (limits.min_dialogue_ratio.is_some() || limits.max_dialogue_ratio.is_some())
        && ctx.analysis.supports(Diagnostic::Rhythm);
    let needs_echoes = limits.max_echoes_per_1k.is_some() && ctx.analysis.supports(Diagnostic::Echoes);
    let chapter = ctx.chapter_parser();
    let files = ctx.map_inputs(&args.input, args.since.as_deref(), |(name, text, format), lines| {
        let speech =
            format != bluepencil::Format::Fountain && (needs_dialogue || needs_echoes && !ctx.analysis.echo_dialogue);
        let mut doc = if speech || needs_echoes && !ctx.analysis.include_names {
            chapter(name, text, format)
        } else {
            Document::mechanical(name, text, format)
        };
        let overused = if !scoped && limits.max_overused.is_some() && ctx.analysis.supports(Diagnostic::Passive) {
            overuse::count_excluding_names(&mut doc, &ctx.lexicons, &ctx.analysis)
        } else {
            None
        };
        evaluate(ctx, &doc, &styles, lines, overused)
    })?;
    let file_count = files.len();
    let mut violations = Vec::new();
    let mut unassessed = Vec::new();
    let mut insufficient_grade_samples = Vec::new();
    for file in files {
        violations.extend(file.violations);
        for key in file.unassessed {
            if !unassessed.contains(&key) {
                unassessed.push(key);
            }
        }
        insufficient_grade_samples.extend(file.insufficient_grade);
    }
    let failed = violations.iter().any(|v| v.severity == Severity::Error);
    let status = if failed { Status::Failed } else { Status::Ok };

    if ctx.json {
        json::print(&CheckOutput { passed: !failed, violations, unassessed, insufficient_grade_samples })?;
        return Ok(status);
    }
    write_stdout(|out| {
        if violations.is_empty() && !unassessed.is_empty() {
            writeln!(out, "No assessed limits failed ({file_count} files).")?;
        } else if violations.is_empty() {
            writeln!(out, "All checks passed ({file_count} files).")?;
        } else {
            for v in &violations {
                let tag = match v.severity {
                    Severity::Error => "error",
                    Severity::Warn => "warn",
                };
                writeln!(out, "{}: [{tag}] {} is {} (limit {})", v.file, v.rule, trim(v.actual), trim(v.limit))?;
            }
            let (errors, warnings) = (
                violations.iter().filter(|v| v.severity == Severity::Error).count(),
                violations.iter().filter(|v| v.severity == Severity::Warn).count(),
            );
            writeln!(out, "\n{errors} error(s), {warnings} warning(s).")?;
        }
        if !insufficient_grade_samples.is_empty() {
            writeln!(out, "Insufficient sample for a grade in {}.", insufficient_grade_samples.join(", "))?;
        }
        if !unassessed.is_empty() && (insufficient_grade_samples.is_empty() || unassessed.len() > 1) {
            writeln!(out, "Could not assess {} for every input.", unassessed.join(", "))?;
        }
        if scoped {
            writeln!(out, "(--since: skipped whole-document rules: {})", NOT_LINE_SCOPED.join(", "))?;
        }
        Ok(())
    })?;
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

#[derive(Default)]
struct FileChecks {
    violations: Vec<Violation>,
    unassessed: Vec<&'static str>,
    insufficient_grade: Option<String>,
}

fn evaluate(
    ctx: &Context,
    doc: &Document,
    styles: &[Diagnostic],
    lines: &[RangeInclusive<usize>],
    overused: Option<usize>,
) -> FileChecks {
    let c = &ctx.config.check;
    let scoped = !lines.is_empty();
    let mut result = FileChecks::default();
    let mut unavailable = super::report::unassessed(ctx, std::slice::from_ref(doc));
    if overused.is_some() {
        unavailable.retain(|&name| name != "overused");
    }
    let grade = if !scoped && c.max_grade.is_some() && !unavailable.contains(&"readability") {
        let totals = doc.readability_totals();
        if totals.sentences == 0 || totals.words == 0 {
            unavailable.push("readability");
            result.insufficient_grade = Some(doc.name.clone());
            None
        } else {
            Some(totals.score().flesch_kincaid_grade)
        }
    } else {
        None
    };
    let mut assess = |key: &'static str, rule: &str, limit: Option<f64>, actual: f64, minimum: bool| {
        let Some(limit) = limit else { return };
        if unavailable.contains(&metric(key)) {
            if !result.unassessed.contains(&key) {
                result.unassessed.push(key);
            }
        } else if if minimum { actual < limit } else { actual > limit } {
            let rule = match (scoped, key) {
                (false, _) => rule.to_owned(),
                (true, "sentence_words") => "longest sentence in changed lines (words)".to_owned(),
                (true, _) => format!("{rule} (changed lines)"),
            };
            result.violations.push(Violation {
                file: doc.name.clone(),
                rule,
                limit,
                actual,
                severity: c.severity_of(key),
            });
        }
    };

    // Look up each hunk boundary once, not the line and column of every word.
    let line_start = |line| doc.byte_offset(line, 1).unwrap_or(doc.source.len());
    let ranges: Vec<_> = lines.iter().map(|r| line_start(*r.start())..line_start(r.end().saturating_add(1))).collect();
    let selected = |span: Span| {
        !scoped || ranges.get(ranges.partition_point(|r| r.end <= span.start)).is_some_and(|r| r.start <= span.start)
    };
    let total = LazyCell::new(|| {
        if scoped { doc.words().filter(|word| selected(word.span)).count().max(1) } else { doc.word_count() }
    });
    let rate = |count: usize| {
        if count == 0 {
            0.0
        } else if scoped {
            count as f64 / *total as f64 * 1000.0
        } else {
            per_thousand(count, *total)
        }
    };
    let dismissed = LazyCell::new(|| ctx.dismissals.within(doc));
    let keep = |f: &Finding| selected(f.span) && !dismissed.covers(f.rule, f.span);

    if c.max_echoes_per_1k.is_some() {
        let count = echoes::configured(doc, &ctx.lexicons, &ctx.analysis)
            .iter()
            .filter(|e| selected(e.second) && !dismissed.covers("echo", e.second))
            .count();
        assess("echoes", "echoes per 1k words", c.max_echoes_per_1k, rate(count), false);
    }
    let mut findings = style::find(doc, &ctx.lexicons, styles);
    findings.retain(keep);
    let [adverbs, filter, hedges, cliches, tics, passive, nominal] = style::counts(&findings);
    for (key, rule, limit, count) in [
        ("adverbs", "adverbs per 1k words", c.max_adverbs_per_1k, adverbs),
        ("filter", "filter words per 1k words", c.max_filter_per_1k, filter),
        ("hedges", "hedges per 1k words", c.max_hedges_per_1k, hedges),
        ("tics", "tics per 1k words", c.max_tics_per_1k, tics),
        ("passive", "passive per 1k words", c.max_passive_per_1k, passive),
        ("nominal", "nominalizations per 1k words", c.max_nominal_per_1k, nominal),
    ] {
        assess(key, rule, limit, rate(count), false);
    }
    if !scoped {
        assess(
            "overused",
            "overused words",
            c.max_overused.map(|n| n as f64),
            overused.unwrap_or_default() as f64,
            false,
        );
    }
    assess("cliches", "cliches", c.max_cliches.map(|n| n as f64), cliches as f64, false);
    if let Some(limit) = c.max_repeated_starter_runs {
        let count = if unavailable.contains(&"repeated_starter_runs") {
            0
        } else {
            starters::repeated_openers(doc, ctx.config.starters.run).into_iter().filter(keep).count()
        };
        assess("repeated_starter_runs", "repeated opener runs", Some(limit as f64), count as f64, false);
    }
    if let Some(limit) = c.max_monotonous_runs {
        let config = &ctx.config.rhythm;
        let count = if unavailable.contains(&"monotonous_runs") {
            0
        } else {
            rhythm::monotonous_runs(doc, config.run, config.tolerance).into_iter().filter(keep).count()
        };
        assess("monotonous_runs", "monotonous runs", Some(limit as f64), count as f64, false);
    }
    if let Some(limit) = c.max_sentence_words {
        let longest = if unavailable.contains(&"sentence_lengths") {
            0
        } else {
            doc.sentences().filter(|s| selected(s.span)).map(|s| s.words.len()).max().unwrap_or(0)
        };
        assess("sentence_words", "longest sentence (words)", Some(limit as f64), longest as f64, false);
    }
    if !scoped {
        assess("grade", "Flesch-Kincaid grade", c.max_grade, grade.unwrap_or_default(), false);
        let ratio = if (c.max_dialogue_ratio.is_some() || c.min_dialogue_ratio.is_some())
            && !unavailable.contains(&"dialogue")
        {
            dialogue::ratio(doc).ratio
        } else {
            0.0
        };
        assess("dialogue_ratio", "dialogue ratio", c.max_dialogue_ratio, ratio, false);
        if c.min_mattr.is_some() {
            let diversity = if unavailable.contains(&"diversity") {
                0.0
            } else {
                diversity::documents(std::slice::from_ref(doc), 50).mattr
            };
            assess("mattr", "MATTR", c.min_mattr, diversity, true);
        }
        assess("dialogue_ratio", "dialogue ratio", c.min_dialogue_ratio, ratio, true);
    }
    result
}
