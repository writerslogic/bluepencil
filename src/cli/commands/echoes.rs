use anyhow::Result;
use bluepencil::analysis::{self, echoes};
use bluepencil::{Document, EvidenceStatus, Span};
use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::EchoesArgs;
use crate::context::Context;
use crate::explain::{self, Note, Target};
use crate::output::human::{file_banner, ranked};
use crate::output::{excerpt, json, location};

#[derive(Serialize, JsonSchema)]
pub struct EchoLocated {
    pub word: String,
    pub first: String,
    pub second: String,
    pub distance: usize,
    /// Present only with `--explain`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<Note>,
}

#[derive(Serialize, JsonSchema)]
pub struct EchoesFileOutput {
    pub file: String,
    pub distance_unit: &'static str,
    pub echoes: Option<Vec<EchoLocated>>,
    /// Present when the configured exclusions cannot be applied across this file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<EvidenceStatus>,
}

pub fn run(ctx: &Context, args: &EchoesArgs) -> Result<()> {
    let mut config = ctx.analysis.clone();
    config.echo_window = args.window.unwrap_or(config.echo_window);
    config.echo_min_length = args.min_length.unwrap_or(config.echo_min_length);
    config.include_names |= args.names;
    let docs = if config.include_names && config.echo_dialogue && (!ctx.explain || args.summary) {
        ctx.mechanical_documents(&args.input)?
    } else {
        ctx.chaptered_documents(&args.input)?
    };
    let unit = ctx.echo_unit();
    let results: Vec<_> = docs
        .iter()
        .map(|doc| {
            echoes::ready(doc, &config).then(|| {
                let dismissed = ctx.dismissals.within(doc);
                let mut echoes = echoes::configured(doc, &ctx.lexicons, &config);
                echoes.retain(|echo| !dismissed.covers("echo", echo.second));
                echoes
            })
        })
        .collect();

    // Explanations include a speech/narration flag even for purely lexical echoes.
    let mut notes = if ctx.explain && !args.summary {
        let located: Vec<_> = docs
            .iter()
            .zip(&results)
            .filter(|(doc, _)| doc.complete_speech())
            .flat_map(|(doc, es)| {
                es.iter().flatten().map(move |e| {
                    let first = doc.position(e.first.start);
                    let distance = super::report::words_later(e.distance, unit);
                    let message = format!("Repeated {distance} (first at {}:{})", first.line, first.column);
                    (doc, e, message)
                })
            })
            .collect();
        let targets: Vec<_> = located.iter().map(|(doc, echo, message)| Target::echo(doc, echo, message)).collect();
        explain::annotate(ctx, &targets)?.into_iter()
    } else {
        Vec::new().into_iter()
    };
    let mut next_note = |doc: &Document| if doc.complete_speech() { notes.next().flatten() } else { None };

    if ctx.json {
        let out: Vec<_> = docs
            .iter()
            .zip(&results)
            .map(|(d, es)| {
                let echoes = es.as_ref().map(|found| {
                    found
                        .iter()
                        .map(|e| EchoLocated {
                            word: e.word.clone(),
                            first: location(d, e.first),
                            second: location(d, e.second),
                            distance: e.distance,
                            note: next_note(d),
                        })
                        .collect()
                });
                let evidence = es.is_none().then(|| d.evidence_status().clone());
                EchoesFileOutput { file: d.name.clone(), distance_unit: unit, echoes, evidence }
            })
            .collect();
        return json::print(&out);
    }

    let mut total = 0;
    for (doc, es) in docs.iter().zip(&results) {
        file_banner(&docs, doc);
        let Some(es) = es else {
            println!("Echoes were not assessed. Name or dialogue coverage is incomplete.");
            continue;
        };
        total += es.len();
        if args.summary {
            let rows = analysis::ranked(es.iter().map(|echo| (echo.word.as_str(), 1)));
            ranked(&rows, if unit == "characters" { "pair" } else { "word" }, ctx.limit, None);
            continue;
        }
        for e in es {
            println!("{}  {} ({} {unit} apart)", location(doc, e.second), doc.text(e.second), e.distance);
            println!("    {}", excerpt(doc, Span::new(e.first.start, e.second.end), 100));
            if let Some(note) = next_note(doc) {
                explain::print_note(&note);
            }
        }
    }
    if results.iter().all(Option::is_some) {
        println!("\n{total} echoes within {} {unit}", config.echo_window);
    }
    Ok(())
}
