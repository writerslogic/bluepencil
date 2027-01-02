mod adverbs;
mod agreement;
mod arc;
mod cast;
mod check;
mod cliches;
mod completions;
mod config;
mod continuity;
mod count;
mod dialogue;
mod echoes;
mod filter;
mod freq;
mod hapax;
mod hedges;
mod histogram;
mod init;
mod join;
mod nominal;
mod outline;
mod overused;
mod passive;
mod pov;
mod profile;
mod progress;
mod readability;
mod repeats;
pub mod report;
mod review;
mod rhythm;
mod schema;
mod speakers;
mod split;
mod starters;
mod stylometry;
mod tags;
mod tense;
mod tics;
pub mod trend;
mod unique;
mod wdiff;

use std::collections::BTreeMap;

use anyhow::Result;
use bluepencil::analysis::tally;
use bluepencil::{Diagnostic, Document, Finding, Lexicons};

use crate::cli::{Cli, Command, ListArgs};
use crate::context::Context;
use crate::exit::Status;
use crate::explain;
use crate::output::{self, human};

pub fn run(cli: Cli) -> Result<Status> {
    match cli.command {
        Command::Init { force, genre } => return init::run(force, genre),
        Command::Completions { shell } => return completions::run(shell),
        Command::Schema { command } => return schema::run(&command),
        _ => {}
    }
    let ctx = Context::new(&cli.global)?;
    let reports_availability = ctx.json && matches!(&cli.command, Command::Readability(_));
    if !reports_availability && diagnostic(&cli.command).is_some_and(|d| !ctx.analysis.supports(d)) {
        let reason = if Diagnostic::Rhythm.supports(&ctx.analysis.language) {
            "its word lists and grammar are English"
        } else {
            "it counts words, which this language does not separate with spaces"
        };
        anyhow::bail!("this command cannot read prose in {} ([project] language): {reason}", ctx.analysis.language);
    }
    if ctx.explain && !supports_explain(&cli.command) {
        anyhow::bail!(
            "--explain is not supported for this command yet (it works with the word-list commands and `echoes`)"
        );
    }
    match cli.command {
        Command::Count(a) => count::run(&ctx, &a),
        Command::Outline(a) => outline::run(&ctx, &a),
        Command::Histogram(a) => histogram::run(&ctx, &a),
        Command::Rhythm(a) => rhythm::run(&ctx, &a),
        Command::Freq(a) => freq::run(&ctx, &a),
        Command::Unique(a) => unique::run(&ctx, &a),
        Command::Stylometry(a) => stylometry::run(&ctx, &a),
        Command::Profile(a) => profile::run(&ctx, &a),
        Command::Hapax(a) => hapax::run(&ctx, &a),
        Command::Repeats(a) => repeats::run(&ctx, &a),
        Command::Echoes(a) => echoes::run(&ctx, &a),
        Command::Starters(a) => starters::run(&ctx, &a),
        Command::Tics(a) => tics::run(&ctx, &a),
        Command::Filter(a) => filter::run(&ctx, &a),
        Command::Hedges(a) => hedges::run(&ctx, &a),
        Command::Adverbs(a) => adverbs::run(&ctx, &a),
        Command::Cliches(a) => cliches::run(&ctx, &a),
        Command::Passive(a) => passive::run(&ctx, &a),
        Command::Agreement(a) => agreement::run(&ctx, &a),
        Command::Overused(a) => overused::run(&ctx, &a),
        Command::Wdiff(a) => wdiff::run(&ctx, &a),
        Command::Split(a) => split::run(&ctx, &a),
        Command::Join(a) => join::run(&ctx, &a),
        Command::Progress(a) => progress::run(&ctx, &a),
        Command::Readability(a) => readability::run(&ctx, &a),
        Command::Dialogue(a) => dialogue::run(&ctx, &a),
        Command::Continuity(a) => continuity::run(&ctx, &a),
        Command::Cast(a) => cast::run(&ctx, &a),
        Command::Nominal(a) => nominal::run(&ctx, &a),
        Command::Tags(a) => tags::run(&ctx, &a),
        Command::Speakers(a) => speakers::run(&ctx, &a),
        Command::Tense(a) => tense::run(&ctx, &a),
        Command::Pov(a) => pov::run(&ctx, &a),
        Command::Arc(a) => arc::run(&ctx, &a),
        Command::Config => config::run(&ctx),
        Command::Report(a) => report::run(&ctx, &a),
        Command::Review(a) => review::run(&ctx, &a),
        Command::Check(a) => return check::run(&ctx, &a),
        Command::Init { .. } | Command::Completions { .. } | Command::Schema { .. } => unreachable!(),
    }?;
    Ok(Status::Ok)
}

/// The diagnostic a command reports, whose language support it shares. Readability formulas, the
/// overused-word baseline, and the measures behind `profile`, `arc` and `stylometry` (valence, modifiers,
/// function words, contractions, adverb and passive rates) are calibrated on English, like the passive
/// voice rule.
fn diagnostic(command: &Command) -> Option<Diagnostic> {
    Some(match command {
        Command::Tics(_) => Diagnostic::Tics,
        Command::Filter(_) => Diagnostic::Filter,
        Command::Hedges(_) => Diagnostic::Hedges,
        Command::Adverbs(_) => Diagnostic::Adverbs,
        Command::Cliches(_) => Diagnostic::Cliches,
        Command::Passive(_) => Diagnostic::Passive,
        Command::Nominal(_) => Diagnostic::Nominalizations,
        Command::Echoes(_) => Diagnostic::Echoes,
        Command::Repeats(_) => Diagnostic::Repetition,
        Command::Starters(_) => Diagnostic::Starters,
        Command::Rhythm(_) => Diagnostic::Rhythm,
        Command::Tense(_) => Diagnostic::Tense,
        Command::Pov(_) => Diagnostic::Pov,
        Command::Tags(_) => Diagnostic::DialogueTags,
        Command::Agreement(_) => Diagnostic::Agreement,
        Command::Readability(_) => Diagnostic::Passive,
        Command::Overused(a) if a.author_reference.is_empty() => Diagnostic::Passive,
        Command::Profile(_) | Command::Arc(_) | Command::Stylometry(_) => Diagnostic::Passive,
        _ => return None,
    })
}

fn supports_explain(command: &Command) -> bool {
    matches!(
        command,
        Command::Tics(_)
            | Command::Filter(_)
            | Command::Hedges(_)
            | Command::Adverbs(_)
            | Command::Cliches(_)
            | Command::Passive(_)
            | Command::Nominal(_)
            | Command::Echoes(_)
            | Command::Review(_)
    )
}

type Finder = fn(&Document, &Lexicons) -> Vec<Finding>;

#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct ListOutput {
    pub total: usize,
    pub per_1k_words: f64,
    pub summary: Vec<(String, usize)>,
    pub findings: Vec<output::Located>,
    /// Incomplete dialogue coverage can affect review scores and notes.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub unassessed: BTreeMap<String, bluepencil::EvidenceStatus>,
}

/// Shared driver for commands that locate words or phrases from a list.
pub(crate) fn list_command(ctx: &Context, args: &ListArgs, find: Finder, label: &str) -> Result<()> {
    // Only `--explain` reads dialogue evidence; the lists themselves are mechanical.
    let explaining = ctx.explain && !args.summary;
    let docs = if explaining { ctx.chaptered_documents(&args.input)? } else { ctx.mechanical_documents(&args.input)? };
    let per_doc: Vec<Vec<Finding>> =
        docs.iter().map(|d| ctx.dismissals.within(d).kept(find(d, &ctx.lexicons))).collect();
    list_findings(ctx, args, &docs, &per_doc, None, label)
}

/// Prints each document's findings, with notes when asked to explain them.
fn list_findings(
    ctx: &Context,
    args: &ListArgs,
    docs: &[Document],
    per_doc: &[Vec<Finding>],
    confidence: Option<&[u8]>,
    label: &str,
) -> Result<()> {
    let explaining = ctx.explain && !args.summary;
    let unassessed: BTreeMap<_, _> = docs
        .iter()
        .filter(|doc| (confidence.is_some() || explaining) && !doc.complete_speech())
        .map(|doc| (doc.name.clone(), doc.evidence_status().clone()))
        .collect();
    let total_words: usize = docs.iter().map(Document::word_count).sum();
    let all: Vec<Finding> = per_doc.iter().flatten().cloned().collect();
    let items: Vec<(&Document, &Finding)> =
        docs.iter().zip(per_doc).flat_map(|(d, fs)| fs.iter().map(move |f| (d, f))).collect();
    let notes = if explaining {
        let targets: Vec<_> = items
            .iter()
            .map(|(d, f)| explain::Target { doc: d, span: f.span, rule: f.rule, message: &f.message })
            .collect();
        explain::annotate(ctx, &targets)?
    } else {
        Vec::new()
    };

    if ctx.json {
        let mut findings: Vec<_> = items.iter().map(|(d, f)| output::locate(d, f)).collect();
        for (located, note) in findings.iter_mut().zip(notes) {
            located.note = note;
        }
        for (located, &confidence) in findings.iter_mut().zip(confidence.unwrap_or_default()) {
            located.confidence = Some(confidence);
        }
        return output::json::print(&ListOutput {
            total: all.len(),
            per_1k_words: bluepencil::stats::per_thousand(all.len(), total_words),
            summary: tally(&all),
            findings,
            unassessed,
        });
    }

    for file in unassessed.keys() {
        eprintln!("Dialogue coverage is incomplete for {file}. Some observations may change.");
    }
    if args.summary {
        human::ranked(&tally(&all), label, ctx.limit, Some(total_words));
    } else if notes.is_empty() {
        human::findings(&items);
    } else {
        human::findings_with_notes(&items, &notes);
    }
    println!("\n{} found, {:.1} per 1,000 words", all.len(), bluepencil::stats::per_thousand(all.len(), total_words));
    Ok(())
}
