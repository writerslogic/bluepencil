use anyhow::Result;
use bluepencil::analysis::diversity::{Diversity, documents};
use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::UniqueArgs;
use crate::context::Context;
use crate::output::human::thousands;
use crate::output::json;
use crate::output::table::{Align, Table};

#[derive(Serialize, JsonSchema)]
pub struct FileDiversity {
    pub file: String,
    pub diversity: Diversity,
}

#[derive(Serialize, JsonSchema)]
pub struct UniqueOutput {
    pub files: Vec<FileDiversity>,
    pub total: Diversity,
}

pub fn run(ctx: &Context, args: &UniqueArgs) -> Result<()> {
    let docs = ctx.mechanical_documents(&args.input)?;
    let files: Vec<_> = docs
        .iter()
        .map(|doc| FileDiversity {
            file: doc.name.clone(),
            diversity: documents(std::slice::from_ref(doc), args.window),
        })
        .collect();
    let total = match files.as_slice() {
        [file] => file.diversity,
        _ => documents(&docs, args.window),
    };

    if ctx.json {
        return json::print(&UniqueOutput { files, total });
    }
    let mut t = Table::new(&[
        ("file", Align::Left),
        ("words", Align::Right),
        ("unique", Align::Right),
        ("ttr", Align::Right),
        ("mattr", Align::Right),
    ]);
    let cells = |n: &str, d: &Diversity| {
        vec![n.to_string(), thousands(d.words), thousands(d.unique), format!("{:.3}", d.ttr), format!("{:.3}", d.mattr)]
    };
    for row in &files {
        t.row(cells(&row.file, &row.diversity));
    }
    if files.len() > 1 {
        t.row(cells("total", &total));
    }
    t.print();
    println!(
        "\nMATTR uses a {}-word window and is comparable across texts of different lengths; raw TTR is not.",
        args.window
    );
    Ok(())
}
