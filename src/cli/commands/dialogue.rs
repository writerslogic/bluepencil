use anyhow::Result;
use bluepencil::EvidenceStatus;
use bluepencil::analysis::dialogue::{DialogueRatio, by_section, ratio};
use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::Input;
use crate::context::Context;
use crate::output::chart::bar;
use crate::output::human::thousands;
use crate::output::json;
use crate::output::table::{Align, Table};

#[derive(Serialize, JsonSchema)]
pub struct DialogueSection {
    pub section: String,
    pub dialogue: DialogueRatio,
}

#[derive(Serialize, JsonSchema)]
pub struct DialogueOutput {
    pub file: String,
    pub dialogue: Option<DialogueRatio>,
    pub sections: Vec<DialogueSection>,
    /// Present when speech could not be assessed across this file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<EvidenceStatus>,
}

pub fn run(ctx: &Context, input: &Input) -> Result<()> {
    let docs = ctx.chaptered_documents(input)?;
    if ctx.json {
        let out: Vec<_> = docs
            .iter()
            .map(|d| {
                if !d.complete_speech() {
                    return DialogueOutput {
                        file: d.name.clone(),
                        dialogue: None,
                        sections: Vec::new(),
                        evidence: Some(d.evidence_status().clone()),
                    };
                }
                let sections: Vec<_> = by_section(d)
                    .into_iter()
                    .map(|(section, dialogue)| DialogueSection { section, dialogue })
                    .collect();
                DialogueOutput { file: d.name.clone(), dialogue: Some(ratio(d)), sections, evidence: None }
            })
            .collect();
        return json::print(&out);
    }
    let mut t = Table::new(&[
        ("file / section", Align::Left),
        ("dialogue", Align::Right),
        ("narration", Align::Right),
        ("ratio", Align::Right),
        ("", Align::Left),
    ]);
    let cells = |name: String, r: &DialogueRatio| {
        vec![
            name,
            thousands(r.dialogue_words),
            thousands(r.narration_words),
            format!("{:.0}%", r.ratio * 100.0),
            bar((r.ratio * 1000.0) as usize, 1000, 20),
        ]
    };
    let mut total = DialogueRatio::default();
    for d in &docs {
        if !d.complete_speech() {
            t.row(vec![
                d.name.clone(),
                "n/a".into(),
                "n/a".into(),
                "n/a".into(),
                "Speech coverage unavailable or incomplete".into(),
            ]);
            continue;
        }
        let r = ratio(d);
        total = total.merge(r);
        t.row(cells(d.name.clone(), &r));
        let secs = by_section(d);
        if secs.len() > 1 {
            for (title, r) in &secs {
                t.row(cells(format!("  {}", title.chars().take(40).collect::<String>()), r));
            }
        }
    }
    if docs.len() > 1 && docs.iter().all(|doc| doc.complete_speech()) {
        t.row(cells("total".into(), &total));
    }
    t.print();
    Ok(())
}
