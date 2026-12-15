use anyhow::Result;
use bluepencil::analysis::repetition::repeats;
use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::RepeatsArgs;
use crate::context::Context;
use crate::output::human::file_banner;
use crate::output::table::{Align, Table};
use crate::output::{json, location};

#[derive(Serialize, JsonSchema)]
pub struct RepeatEntry {
    pub phrase: String,
    pub words: usize,
    pub count: usize,
    pub locations: Vec<String>,
}

#[derive(Serialize, JsonSchema)]
pub struct RepeatsFileOutput {
    pub file: String,
    pub repeats: Vec<RepeatEntry>,
}

pub fn run(ctx: &Context, args: &RepeatsArgs) -> Result<()> {
    let docs = ctx.mechanical_documents(&args.input)?;
    let cfg = &ctx.config.repeats;
    let min = args.min.unwrap_or(cfg.min).max(1);
    let max = args.max.unwrap_or(cfg.max).max(min);
    let count = args.count.unwrap_or(cfg.count).max(2);

    if ctx.json {
        let out: Vec<_> = docs
            .iter()
            .map(|d| {
                let reps: Vec<_> = ctx
                    .dismissals
                    .within(d)
                    .repeats(repeats(d, &ctx.lexicons, min, max, count), count)
                    .into_iter()
                    .map(|r| {
                        let locations: Vec<_> = r.spans.iter().map(|s| location(d, *s)).collect();
                        RepeatEntry { phrase: r.phrase, words: r.words, count: r.count, locations }
                    })
                    .collect();
                RepeatsFileOutput { file: d.name.clone(), repeats: reps }
            })
            .collect();
        return json::print(&out);
    }

    for doc in &docs {
        file_banner(&docs, doc);
        let reps = ctx.dismissals.within(doc).repeats(repeats(doc, &ctx.lexicons, min, max, count), count);
        if reps.is_empty() {
            println!("No repeated phrases of {min} to {max} words.");
            continue;
        }
        if args.locations {
            for r in reps.iter().take(ctx.limit) {
                println!("{}  ({}x)", r.phrase, r.count);
                for s in &r.spans {
                    println!("    {}", location(doc, *s));
                }
            }
        } else {
            let mut t = Table::new(&[("count", Align::Right), ("phrase", Align::Left), ("first seen", Align::Left)]);
            for r in reps.iter().take(ctx.limit) {
                t.row(vec![r.count.to_string(), r.phrase.clone(), location(doc, r.spans[0])]);
            }
            t.print();
        }
        if reps.len() > ctx.limit {
            println!("… {} more (use -n to show more)", reps.len() - ctx.limit);
        }
    }
    Ok(())
}
