use anyhow::Result;
use bluepencil::analysis::readability::{
    Availability, ReadabilityMethod, SectionReadability, SmogAnalysis, measure, sections,
};
use bluepencil::stats::readability::{Readability, ReadabilityTotals};
use bluepencil::{Diagnostic, Document};
use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::Input;
use crate::context::Context;
use crate::output::human::{file_banner, thousands};
use crate::output::json;
use crate::output::table::{Align, Table};

#[derive(Serialize, JsonSchema)]
pub struct FileReadability {
    pub file: String,
    /// Legacy scores. Use them only when availability is complete.
    pub document: Readability,
    pub sections: Vec<SectionReadability>,
    pub method: ReadabilityMethod,
    pub availability: Availability,
    pub totals: ReadabilityTotals,
    pub smog: SmogAnalysis,
}

impl FileReadability {
    fn new(doc: &Document, english: bool) -> Self {
        let reading = measure(doc, ReadabilityMethod::BluePencil, english);
        Self {
            file: doc.name.clone(),
            document: reading.scores.unwrap_or_default(),
            sections: if english { sections(doc) } else { Vec::new() },
            method: reading.method,
            availability: reading.availability,
            totals: reading.totals,
            smog: reading.smog,
        }
    }
}

pub fn run(ctx: &Context, input: &Input) -> Result<()> {
    let docs = ctx.mechanical_documents(input)?;
    let english = ctx.analysis.supports(Diagnostic::Passive);
    if ctx.json {
        let out: Vec<_> = docs.iter().map(|doc| FileReadability::new(doc, english)).collect();
        return json::print(&out);
    }
    for doc in &docs {
        file_banner(&docs, doc);
        let reading = FileReadability::new(doc, english);
        match reading.availability {
            Availability::Complete => {}
            Availability::InsufficientSample => {
                println!("Insufficient sample for readability.");
                continue;
            }
            Availability::UnsupportedLanguage => {
                println!("Readability is unavailable in this language.");
                continue;
            }
        }
        let mut t = Table::new(&[
            ("section", Align::Left),
            ("words", Align::Right),
            ("ease", Align::Right),
            ("grade", Align::Right),
            ("fog", Align::Right),
            ("cli", Align::Right),
            ("ari", Align::Right),
        ]);
        let cells = |title: &str, r: &Readability| {
            vec![
                title.chars().take(40).collect(),
                thousands(r.words),
                format!("{:.1}", r.flesch_reading_ease),
                format!("{:.1}", r.flesch_kincaid_grade),
                format!("{:.1}", r.gunning_fog),
                format!("{:.1}", r.coleman_liau),
                format!("{:.1}", r.automated_readability),
            ]
        };
        if reading.sections.len() > 1 {
            for s in &reading.sections {
                t.row(cells(&s.title, &s.scores));
            }
        }
        t.row(cells("whole document", &reading.document));
        t.print();
        match reading.smog.grade {
            Some(grade) => println!("SMOG grade {grade:.1} from 30 complete sentences."),
            None => println!("SMOG needs 30 complete sentences. Found {}.", reading.smog.eligible_sentence_count),
        }
    }
    println!(
        "\nease: Flesch reading ease (higher is easier). grade: Flesch-Kincaid. fog: Gunning. cli: Coleman-Liau. ari: Automated Readability."
    );
    Ok(())
}
