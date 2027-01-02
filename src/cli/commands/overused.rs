use anyhow::Result;
use bluepencil::analysis::overuse::{AuthorBaseline, Overused, overused};
use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::{Input, OverusedArgs};
use crate::context::{Context, RequiredEvidence};
use crate::output::json;
use crate::output::table::{Align, Table};

#[derive(Serialize, JsonSchema)]
pub struct OverusedOutput {
    pub words: Vec<Overused>,
}

pub fn run(ctx: &Context, args: &OverusedArgs) -> Result<()> {
    let docs = ctx.chaptered_documents(&args.input)?;
    if args.author_reference.iter().any(|path| path == "-") {
        anyhow::bail!("author references must be files");
    }
    RequiredEvidence::Names.require(&docs)?;
    let rows = if args.author_reference.is_empty() {
        overused(&docs, &ctx.lexicons, args.min_ratio, args.min_count)
    } else {
        let references = ctx.mechanical_documents(&Input { files: args.author_reference.clone() })?;
        let profile = AuthorBaseline::fit(&references, &ctx.lexicons).map_err(anyhow::Error::msg)?;
        profile.overused(&docs, &ctx.lexicons, args.min_ratio, args.min_count)
    };

    if ctx.json {
        return json::print(&OverusedOutput { words: rows.iter().take(ctx.limit).cloned().collect() });
    }

    if rows.is_empty() {
        if args.author_reference.is_empty() && ctx.lexicons.english_frequency.is_empty() {
            println!("No baseline frequency data bundled; `overused` has nothing to compare against.");
        } else {
            println!("Nothing found.");
        }
        return Ok(());
    }

    let mut t = Table::new(&[
        ("word", Align::Left),
        ("count", Align::Right),
        ("doc/1M", Align::Right),
        ("baseline/1M", Align::Right),
        ("ratio", Align::Right),
    ]);
    for r in rows.iter().take(ctx.limit) {
        t.row(vec![
            r.word.clone(),
            r.count.to_string(),
            format!("{:.1}", r.document_per_million),
            format!("{:.1}", r.baseline_per_million),
            format!("{:.1}x", r.ratio),
        ]);
    }
    t.print();
    println!("\n{} words found", rows.len());
    Ok(())
}
