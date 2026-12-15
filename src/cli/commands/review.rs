//! `review`: the findings the language server and the VS Code extension show, from the same engine.
use anyhow::Result;
use bluepencil::engine::FindingRef;
use bluepencil::{AnalysisEngine, CancellationToken, Document, Finding, review};

use super::list_findings;
use crate::cli::ListArgs;
use crate::context::{Context, parallel};

pub fn run(ctx: &Context, args: &ListArgs) -> Result<()> {
    let docs = ctx.chaptered_documents(&args.input)?;
    let per_doc = parallel(docs.iter().collect(), |doc| read(ctx, doc)).into_iter().collect::<Result<Vec<_>>>()?;
    list_findings(ctx, args, &docs, &per_doc, "findings")
}

fn read(ctx: &Context, doc: &Document) -> Result<Vec<Finding>> {
    let mut engine = AnalysisEngine::from_document(doc.clone(), ctx.config.analysis(), ctx.lexicons.clone())
        .map_err(anyhow::Error::msg)?;
    while engine.pending() > 0 {
        if engine.advance(usize::MAX, &CancellationToken::default()).resource_limited {
            anyhow::bail!("{} needs more memory than the analysis budget allows", doc.name);
        }
    }
    let owned = |f: FindingRef<'_>| Finding { rule: f.rule, message: f.message.to_owned(), span: f.span };
    let dismissed = ctx.dismissals.within(engine.document());
    Ok(review::findings(&engine, &dismissed, None).into_iter().map(owned).collect())
}
