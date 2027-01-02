//! `review`: the findings the language server and the VS Code extension show, from the same engine.
use anyhow::Result;
use bluepencil::engine::FindingRef;
use bluepencil::{AnalysisEngine, CancellationToken, Document, Finding, review};

use super::list_findings;
use crate::cli::ReviewArgs;
use crate::context::{Context, parallel};

#[derive(Default)]
struct Review {
    findings: Vec<Finding>,
    confidence: Vec<u8>,
    hidden: usize,
}

pub fn run(ctx: &Context, args: &ReviewArgs) -> Result<()> {
    let docs = ctx.chaptered_documents(&args.list.input)?;
    let least = if args.all { 0 } else { ctx.config.review.confidence };
    let (docs, read): (Vec<_>, Vec<_>) =
        parallel(docs, |doc| read(ctx, doc, least)).into_iter().collect::<Result<_>>()?;
    let hidden: usize = read.iter().map(|doc| doc.hidden).sum();
    let confidence: Vec<u8> = read.iter().flat_map(|doc| doc.confidence.iter().copied()).collect();
    let per_doc: Vec<_> = read.into_iter().map(|doc| doc.findings).collect();
    list_findings(ctx, &args.list, &docs, &per_doc, Some(&confidence), "findings")?;
    if hidden > 0 && !ctx.json {
        println!("{hidden} weaker findings not shown; --all lists them");
    }
    Ok(())
}

fn read(ctx: &Context, doc: Document, least: u8) -> Result<(Document, Review)> {
    let mut engine =
        AnalysisEngine::from_document(doc, ctx.analysis.clone(), ctx.lexicons.clone()).map_err(anyhow::Error::msg)?;
    while engine.pending() > 0 {
        if engine.advance(usize::MAX, &CancellationToken::default()).resource_limited {
            anyhow::bail!("{} needs more memory than the analysis budget allows", engine.document().name);
        }
    }
    let dismissed = ctx.dismissals.within(engine.document());
    let mut all = 0;
    review::visit(&engine, &dismissed, 0, None, |_| all += 1);
    let mut read = Review::default();
    for finding in review::findings(&engine, &dismissed, least, None) {
        read.confidence.push(review::confidence(engine.document(), &dismissed, &finding));
        let FindingRef { rule, message, span, .. } = finding;
        read.findings.push(Finding { rule, message: message.to_owned(), span });
    }
    read.hidden = all - read.findings.len();
    Ok((engine.into_document(), read))
}
