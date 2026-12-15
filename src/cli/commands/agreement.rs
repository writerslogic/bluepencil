use anyhow::{Result, bail};
use bluepencil::engine::{AnalysisSnapshot, TrackedFinding, WorkCounters};
use bluepencil::{
    AgreementExplanation, AnalysisConfig, AnalysisEngine, CancellationToken, Depth, Diagnostic, Lexicons,
};
use serde::Serialize;

use crate::cli::AgreementArgs;
use crate::context::Context;
use crate::output;

#[derive(Serialize)]
struct ResultForFile {
    file: String,
    #[serde(flatten)]
    snapshot: AnalysisSnapshot,
    work: WorkCounters,
    #[serde(skip_serializing_if = "Option::is_none")]
    explanation: Option<AgreementExplanation>,
}

pub fn run(ctx: &Context, args: &AgreementArgs) -> Result<()> {
    if args.explain_byte.is_some() && !ctx.json {
        bail!("--explain-byte requires --json");
    }
    let defaults = AnalysisConfig::default();
    let config = AnalysisConfig {
        diagnostics: vec![Diagnostic::Agreement],
        depth: Depth::Local,
        agreement_in_quotes: args.include_quotes,
        agreement_strategy: args.strategy.unwrap_or(defaults.agreement_strategy),
        agreement_min_margin: args.min_margin.unwrap_or(defaults.agreement_min_margin),
        ..defaults
    };
    let mut results = Vec::new();
    for doc in ctx.mechanical_documents(&args.input)? {
        let mut engine =
            AnalysisEngine::from_document(doc, config.clone(), Lexicons::shared()).map_err(anyhow::Error::msg)?;
        let cancel = CancellationToken::default();
        while engine.pending() != 0 {
            if engine.advance(32, &cancel).resource_limited {
                bail!("{}: the agreement analysis memory budget was reached", engine.document().name);
            }
        }
        let dismissed = ctx.dismissals.within(engine.document());
        let keep = |finding: &TrackedFinding| !dismissed.covers(finding.finding.rule, finding.finding.span);
        if ctx.json {
            let mut snapshot = engine.snapshot(None);
            snapshot.findings.retain(keep);
            results.push(ResultForFile {
                file: engine.document().name.clone(),
                snapshot,
                work: engine.counters().clone(),
                explanation: args
                    .explain_byte
                    .map(|byte| engine.explain_agreement(engine.revision(), byte))
                    .transpose()
                    .map_err(anyhow::Error::msg)?
                    .flatten(),
            });
        } else {
            let mut findings = engine.findings(None);
            findings.retain(keep);
            let items: Vec<_> = findings.iter().map(|finding| (engine.document(), &finding.finding)).collect();
            output::human::findings(&items);
        }
    }
    if ctx.json {
        output::json::print(&results)?;
    }
    Ok(())
}
