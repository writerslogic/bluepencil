use anyhow::Result;
use bluepencil::Document;
use bluepencil::analysis::counts::Counts;
use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::Input;
use crate::context::Context;
use crate::output::human::{minutes, thousands};
use crate::output::table::{Align, Table};
use crate::output::{json, write_stdout};

#[derive(Serialize, JsonSchema)]
pub struct FileCounts {
    pub file: String,
    pub counts: Counts,
}

#[derive(Serialize, JsonSchema)]
pub struct CountOutput {
    pub files: Vec<FileCounts>,
    pub total: Counts,
}

pub fn run(ctx: &Context, input: &Input) -> Result<()> {
    let docs = ctx.mechanical_documents(input)?;
    crate::exit::finish(write_counts(ctx, &docs))
}

fn write_counts(ctx: &Context, docs: &[Document]) -> Result<()> {
    let rows: Vec<(String, Counts)> = docs.iter().map(|d| (d.name.clone(), Counts::of(d))).collect();
    let total = rows.iter().fold(Counts::default(), |acc, (_, c)| acc.merge(*c));

    if ctx.json {
        let files = rows.iter().map(|(file, counts)| FileCounts { file: file.clone(), counts: *counts }).collect();
        return json::print(&CountOutput { files, total });
    }

    let mut t = Table::new(&[
        ("file", Align::Left),
        ("words", Align::Right),
        ("chars", Align::Right),
        ("sentences", Align::Right),
        ("paragraphs", Align::Right),
        ("reading", Align::Right),
    ]);
    let cells = |name: &str, c: &Counts| {
        vec![
            name.to_string(),
            thousands(c.words),
            thousands(c.characters),
            thousands(c.sentences),
            thousands(c.paragraphs),
            minutes(c.reading_minutes),
        ]
    };
    for (name, c) in &rows {
        t.row(cells(name, c));
    }
    if rows.len() > 1 {
        t.row(cells("total", &total));
    }
    write_stdout(|out| writeln!(out, "{t}"))
}
