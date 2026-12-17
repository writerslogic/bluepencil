use anyhow::Result;
use bluepencil::analysis::dialogue_tags::attributions;
use bluepencil::narrative_graph::WORTH_QUOTING;
use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::Input;
use crate::context::Context;
use crate::output::json;
use crate::output::table::{Align, Table};

#[derive(Clone, Default, Serialize, JsonSchema)]
pub struct SpeakerTally {
    pub speaker: String,
    /// Lines whose speaker meets Narrative Graph's bar for evidence, or whose chance was not measured.
    pub lines: usize,
    pub words: usize,
    /// Lines whose speaker is a guess less likely than that bar.
    pub guessed_lines: usize,
    pub guessed_words: usize,
}

pub fn run(ctx: &Context, input: &Input) -> Result<()> {
    let docs = ctx.documents(input)?;
    let mut tallies = std::collections::HashMap::<String, SpeakerTally>::new();

    for doc in &docs {
        for a in attributions(doc, &ctx.lexicons) {
            let guessed = a.speaker_confidence.is_some_and(|chance| chance < WORTH_QUOTING);
            let speaker = match a.speaker {
                Some(id) => ctx.config.cast.name_of(&id).map_or(id, str::to_owned),
                None => "(unattributed)".to_string(),
            };
            let words = doc.text(a.dialogue).split_whitespace().count();
            let entry = tallies.entry(speaker).or_default();
            if guessed {
                entry.guessed_lines += 1;
                entry.guessed_words += words;
            } else {
                entry.lines += 1;
                entry.words += words;
            }
        }
    }

    let mut rows: Vec<SpeakerTally> =
        tallies.into_iter().map(|(speaker, tally)| SpeakerTally { speaker, ..tally }).collect();
    rows.sort_by(|a, b| {
        (b.words + b.guessed_words).cmp(&(a.words + a.guessed_words)).then_with(|| a.speaker.cmp(&b.speaker))
    });

    if ctx.json {
        return json::print(&rows.iter().take(ctx.limit).cloned().collect::<Vec<_>>());
    }

    if rows.is_empty() {
        println!("No dialogue found.");
        return Ok(());
    }

    let mut t = Table::new(&[
        ("speaker", Align::Left),
        ("lines", Align::Right),
        ("words", Align::Right),
        ("guessed lines", Align::Right),
        ("guessed words", Align::Right),
    ]);
    for r in rows.iter().take(ctx.limit) {
        t.row(vec![
            r.speaker.clone(),
            r.lines.to_string(),
            r.words.to_string(),
            r.guessed_lines.to_string(),
            r.guessed_words.to_string(),
        ]);
    }
    t.print();
    println!(
        "\n{} speaker(s) found. Guessed lines name a speaker less than {:.0}% likely to be right.",
        rows.len(),
        WORTH_QUOTING * 100.0
    );
    Ok(())
}
