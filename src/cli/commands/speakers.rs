use std::collections::{HashMap, HashSet};

use anyhow::Result;
use bluepencil::analysis::dialogue_tags::{Attribution, attributions};
use bluepencil::narrative_graph::WORTH_QUOTING;
use bluepencil::{Coverage, Document};
use schemars::JsonSchema;
use serde::Serialize;

use crate::cli::Input;
use crate::context::Context;
use crate::output::json;
use crate::output::table::{Align, Table};

#[derive(Serialize, JsonSchema)]
pub struct SpeakerTally {
    pub speaker: String,
    /// Coverage across all input documents, independent of whether this speaker was identified.
    pub coverage: Coverage,
    #[serde(flatten)]
    counts: Counts,
}

#[derive(Default, Serialize, JsonSchema)]
struct Counts {
    /// Supported turns for named speakers, unresolved turns for (unattributed).
    lines: usize,
    words: usize,
    /// Low-confidence guesses remain in the (unattributed) row.
    guessed_lines: usize,
    guessed_words: usize,
    /// Turns with a reporting tag in the source.
    reported_lines: usize,
    /// Turns with an author-supplied correction.
    supplied_lines: usize,
    /// Turns for which the reader did not measure a probability.
    unknown_confidence_lines: usize,
}

fn tally(doc: &Document, pieces: Vec<Attribution>, tallies: &mut HashMap<Option<String>, Counts>) {
    let mut turns = HashSet::new();
    let mut words = doc.words().peekable();
    for piece in pieces {
        let mut spoken = 0;
        while let Some(word) = words.next_if(|word| word.span.start < piece.dialogue.end) {
            spoken += usize::from(piece.dialogue.contains(word.span));
        }
        let line = usize::from(turns.insert(piece.turn));
        let guessed = piece.speaker.is_none() && piece.speaker_confidence.is_some_and(|chance| chance < WORTH_QUOTING);
        let entry = tallies.entry(piece.speaker).or_default();
        if guessed {
            entry.guessed_lines += line;
            entry.guessed_words += spoken;
        } else {
            entry.lines += line;
            entry.words += spoken;
        }
        if piece.reporting.is_some() {
            entry.reported_lines += line;
        }
        if piece.supplied {
            entry.supplied_lines += line;
        }
        if piece.speaker_confidence.is_none() {
            entry.unknown_confidence_lines += line;
        }
    }
}

pub fn run(ctx: &Context, input: &Input) -> Result<()> {
    let docs = ctx.documents(input)?;
    let mut tallies = HashMap::new();
    let mut coverage = None;
    for doc in &docs {
        let status = doc.evidence_status();
        let issue = match status.speakers {
            Coverage::Complete => None,
            Coverage::Pending => Some("pending"),
            Coverage::Partial => Some("partial"),
            Coverage::Unsupported => Some("unsupported"),
            Coverage::Failed => Some("failed"),
        };
        if let Some(issue) = issue {
            eprintln!("Speaker coverage for {} is {issue} ({} gaps).", doc.name, status.gaps.len());
        }
        coverage = Some(match coverage {
            Some(previous) if previous != status.speakers => Coverage::Partial,
            _ => status.speakers,
        });
        tally(doc, attributions(doc, &ctx.lexicons), &mut tallies);
    }

    let coverage = coverage.unwrap_or(Coverage::Complete);
    let speakers = tallies.keys().flatten().count();
    let mut rows: Vec<_> = tallies
        .into_iter()
        .map(|(id, counts)| {
            let speaker = match id {
                Some(id) => ctx.config.cast.name_of(&id).map_or(id, str::to_owned),
                None => "(unattributed)".to_string(),
            };
            SpeakerTally { speaker, coverage, counts }
        })
        .collect();
    rows.sort_by(|a, b| {
        (b.counts.words + b.counts.guessed_words)
            .cmp(&(a.counts.words + a.counts.guessed_words))
            .then_with(|| a.speaker.cmp(&b.speaker))
    });

    if ctx.json {
        return json::print(&rows[..rows.len().min(ctx.limit)]);
    }

    if rows.is_empty() {
        if coverage == Coverage::Complete {
            println!("No dialogue found.");
        } else {
            println!("No dialogue found in the assessed text. Speaker coverage is incomplete.");
        }
        return Ok(());
    }

    let mut t = Table::new(&[
        ("speaker", Align::Left),
        ("lines", Align::Right),
        ("words", Align::Right),
        ("guessed lines", Align::Right),
        ("guessed words", Align::Right),
        ("reported", Align::Right),
        ("supplied", Align::Right),
        ("unscored", Align::Right),
    ]);
    for r in rows.iter().take(ctx.limit) {
        t.row(vec![
            r.speaker.clone(),
            r.counts.lines.to_string(),
            r.counts.words.to_string(),
            r.counts.guessed_lines.to_string(),
            r.counts.guessed_words.to_string(),
            r.counts.reported_lines.to_string(),
            r.counts.supplied_lines.to_string(),
            r.counts.unknown_confidence_lines.to_string(),
        ]);
    }
    t.print();
    println!(
        "\n{speakers} supported speaker(s). Guesses below {:.0}% stay unattributed. Unscored lines have no probability.",
        WORTH_QUOTING * 100.0
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bluepencil::{Format, Lexicons};

    #[test]
    fn separates_guesses_from_supported_corrections_with_unknown_confidence() {
        let mut doc = Document::parse("test", "“Hello,” said Mara.\n\n“Goodbye,” said Nora.", Format::Plain);
        let mut graph = doc.graph.as_deref().unwrap().clone();
        graph.dialogue.lines[0].confidence = Some(WORTH_QUOTING / 2.0);
        graph.dialogue.lines[1].confidence = None;
        graph.dialogue.lines[1].supplied = true;
        doc.set_graph(std::sync::Arc::new(graph)).unwrap();
        let mut tallies = HashMap::new();
        tally(&doc, attributions(&doc, &Lexicons::shared()), &mut tallies);
        assert_eq!(tallies.len(), 2);
        let unknown = &tallies[&None];
        assert_eq!((unknown.lines, unknown.guessed_lines, unknown.guessed_words), (0, 1, 1));
        let nora = &tallies[&Some("nora".into())];
        assert_eq!((nora.lines, nora.supplied_lines, nora.unknown_confidence_lines), (1, 1, 1));
    }
}
