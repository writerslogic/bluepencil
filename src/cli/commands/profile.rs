use anyhow::Result;
use bluepencil::analysis::profile::{Grain, ProfilePoint, profile};
use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::ProfileArgs;
use crate::context::Context;
use crate::output::json;
use crate::output::table::{Align, Table};

#[derive(Serialize, JsonSchema)]
pub struct ProfilePointOutput {
    /// First and last line of the unit.
    pub lines: [usize; 2],
    #[serde(flatten)]
    pub point: ProfilePoint,
}

#[derive(Serialize, JsonSchema)]
pub struct ProfileFileOutput {
    pub file: String,
    pub points: Vec<ProfilePointOutput>,
}

pub fn run(ctx: &Context, args: &ProfileArgs) -> Result<()> {
    let docs = ctx.mechanical_documents(&args.input)?;
    let grain: Grain = args.by.into();
    let files: Vec<ProfileFileOutput> = docs
        .iter()
        .map(|doc| ProfileFileOutput {
            file: doc.name.clone(),
            points: profile(doc, grain, &ctx.lexicons)
                .into_iter()
                .map(|point| ProfilePointOutput {
                    lines: [doc.position(point.span.start).line, doc.position(point.span.end).line],
                    point,
                })
                .collect(),
        })
        .collect();
    if ctx.json {
        return json::print(&files);
    }
    let blank = || "-".to_owned();
    for file in &files {
        println!("{}", file.file);
        let mut table = Table::new(&[
            ("lines", Align::Left),
            ("words", Align::Right),
            ("diversity", Align::Right),
            ("sentence", Align::Right),
            ("ease", Align::Right),
            ("modifiers", Align::Right),
            ("pauses", Align::Right),
            ("valence", Align::Right),
        ]);
        for p in &file.points {
            let v = p.point.values;
            table.row(vec![
                format!("{}-{}", p.lines[0], p.lines[1]),
                p.point.totals.words.to_string(),
                v.lexical_diversity.map_or_else(blank, |x| format!("{x:.2}")),
                v.sentence_length.map_or_else(blank, |x| format!("{x:.1}")),
                v.reading_ease.map_or_else(blank, |x| format!("{x:.0}")),
                v.modifiers.map_or_else(blank, |x| format!("{:.1}%", x * 100.0)),
                v.pauses.map_or_else(blank, |x| format!("{x:.1}")),
                v.valence.map_or_else(blank, |x| format!("{x:+.2}")),
            ]);
        }
        table.print();
    }
    println!(
        "\ndiversity: MATTR over 50-word windows. sentence: words per sentence. ease: Flesch reading ease.\n\
         modifiers: adjectives and adverbs among words. pauses: commas, semicolons, colons, and dashes per 100 words.\n\
         valence: mean VADER sentiment of the sentences, from -1 to +1."
    );
    Ok(())
}
