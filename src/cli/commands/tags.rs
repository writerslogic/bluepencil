use std::collections::BTreeMap;

use anyhow::Result;
use bluepencil::EvidenceStatus;
use bluepencil::analysis::{
    self,
    dialogue_tags::{TagKind, attributions, unquoted_thoughts},
};
use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::ListArgs;
use crate::context::Context;
use crate::output::human::ranked;
use crate::output::table::{Align, Table};
use crate::output::{json, location};

#[derive(Serialize, JsonSchema)]
pub struct TagRow {
    pub location: String,
    pub kind: &'static str,
    pub verb: String,
}

#[derive(Serialize, JsonSchema)]
pub struct TagsOutput {
    pub plain: usize,
    pub adverb: usize,
    pub showy: usize,
    /// Thought rather than speech, inside or outside quotation marks.
    pub thought: usize,
    /// Actions punctuated as speech ("“Fine,” she shrugged").
    pub beat: usize,
    pub untagged: usize,
    pub tags: Vec<TagRow>,
    /// Files excluded from these counts because speech coverage was incomplete.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub unassessed: BTreeMap<String, EvidenceStatus>,
}

fn bucket(kind: TagKind, adverb: bool) -> &'static str {
    match (kind, adverb) {
        (TagKind::Showy, _) => "showy",
        (TagKind::Thought, _) => "thought",
        (TagKind::Beat, _) => "beat",
        (TagKind::Plain, true) => "adverb",
        (TagKind::Plain, false) => "plain",
    }
}

pub fn run(ctx: &Context, args: &ListArgs) -> Result<()> {
    let docs = ctx.documents(&args.input)?;
    let mut untagged = 0usize;
    let mut rows = Vec::new();
    let mut unassessed = BTreeMap::new();

    for doc in &docs {
        if !doc.complete_speech() {
            unassessed.insert(doc.name.clone(), doc.evidence_status().clone());
            continue;
        }
        let dismissed = ctx.dismissals.within(doc);
        for a in attributions(doc, &ctx.lexicons) {
            let Some(tag_span) = a.tag else {
                untagged += 1;
                continue;
            };
            let kind = bucket(a.kind.expect("tag implies kind"), a.adverb);
            let rule = match kind {
                "showy" => "dialogue-tag",
                "beat" => "dialogue-beat",
                "adverb" => "adverbial-tag",
                _ => "",
            };
            if !rule.is_empty() && dismissed.covers(rule, tag_span) {
                continue;
            }
            rows.push(TagRow { location: location(doc, tag_span), kind, verb: doc.text(tag_span).to_lowercase() });
        }
        rows.extend(unquoted_thoughts(doc, &ctx.lexicons).into_iter().map(|span| TagRow {
            location: location(doc, span),
            kind: "thought",
            verb: doc.text(span).to_lowercase(),
        }));
    }

    let count = |kind: &str| rows.iter().filter(|r| r.kind == kind).count();
    let (plain, adverb, showy) = (count("plain"), count("adverb"), count("showy"));
    let (thought, beat) = (count("thought"), count("beat"));

    if ctx.json {
        return json::print(&TagsOutput {
            plain,
            adverb,
            showy,
            thought,
            beat,
            untagged,
            tags: rows.into_iter().take(ctx.limit).collect(),
            unassessed,
        });
    }

    for file in unassessed.keys() {
        println!("Skipped {file} because speech coverage is incomplete.");
    }
    if rows.is_empty() && untagged == 0 {
        if unassessed.is_empty() {
            println!("No dialogue found.");
        }
        return Ok(());
    }

    if args.summary {
        let labels: Vec<String> = rows.iter().map(|r| format!("{} ({})", r.verb, r.kind)).collect();
        let tally = analysis::ranked(labels.iter().map(|label| (label.as_str(), 1)));
        ranked(&tally, "tag", ctx.limit, None);
    } else {
        let mut t = Table::new(&[("location", Align::Left), ("kind", Align::Left), ("verb", Align::Left)]);
        for r in rows.iter().take(ctx.limit) {
            t.row(vec![r.location.clone(), r.kind.to_string(), r.verb.clone()]);
        }
        t.print();
    }
    println!(
        "\n{plain} plain, {adverb} adverb-modified, {showy} showy, {thought} thought, {beat} action beats, {untagged} untagged"
    );
    Ok(())
}
