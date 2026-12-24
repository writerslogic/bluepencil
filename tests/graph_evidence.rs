#![cfg(feature = "graph")]
use bluepencil::{
    AnalysisConfig, AnalysisEngine, CancellationToken, Document, Format, Lexicons, Span, analysis, narrative_graph,
};
use std::sync::Arc;

#[test]
fn precomputed_evidence_reuses_extraction_and_preserves_unicode_offsets() {
    let source = "😀 Mara said, \"The café is quiet.\"";
    let evidence = Arc::new(narrative_graph::analyze_document(source, &Default::default()).unwrap());
    let mut invalid = (*evidence).clone();
    invalid.story.voices[0].roles[0].evidence.push([1, 4]);
    let mut doc = Document::mechanical("test", source, Format::Plain);
    assert!(doc.set_graph(Arc::new(invalid)).is_err());
    assert!(doc.graph.is_none());
    let doc = Document::with_graph("test", source, Format::Plain, evidence.clone());
    assert!(Arc::ptr_eq(doc.graph.as_ref().unwrap(), &evidence));
    assert!(analysis::dialogue::ratio(&doc).dialogue_words > 0);
    for span in &doc.dialogue {
        assert!(source.get(span.start..span.end).is_some());
    }
    let at = source.find("Mara").unwrap();
    assert_eq!(doc.position(at).column, 3);
    assert_eq!(source[..at].encode_utf16().count(), 3);
}

#[test]
fn chapters_read_the_same_names_and_dialogue_as_a_supplied_graph() {
    let source = "Mara met Julian at the station. “I waited for you,” Mara said.\n\nJulian answered, “I came as soon as I could.” Mara smiled.";
    let graph = Arc::new(narrative_graph::analyze_document(source, &Default::default()).unwrap());
    let supplied = Document::with_graph("t", source, Format::Plain, graph);
    let read = Document::parse_by_chapter("t", source, Format::Plain);
    assert_eq!(read.dialogue.len(), 2);
    assert_eq!(read.dialogue, supplied.dialogue);
    let names = analysis::echoes::proper_nouns(&read);
    assert!(names.contains("julian"));
    assert_eq!(names, analysis::echoes::proper_nouns(&supplied));
}

#[test]
fn smog_requires_thirty_complete_sentences() {
    assert!(analysis::readability::smog(&Document::parse("short", "A sentence.", Format::Plain)).is_none());
    let text = "Communication improves understanding. ".repeat(30);
    let doc = Document::parse("long", text, Format::Plain);
    assert!(analysis::readability::smog(&doc).unwrap().is_finite());
}

#[test]
fn identical_masked_prose_reuses_evidence_across_source_revisions() {
    let doc = Document::mechanical("source.md", "# One\n\nMara said, “The café is quiet.”", Format::Markdown);
    let evidence = Arc::new(narrative_graph::analyze_document(&doc.prose, &Default::default()).unwrap());
    let mut engine = AnalysisEngine::from_document(doc, AnalysisConfig::default(), Lexicons::shared()).unwrap();
    engine.set_graph_document(0, evidence.clone()).unwrap();
    engine.replace(0, Span::new(2, 5), "Two").unwrap();
    assert_eq!(engine.revision(), 1);
    assert!(Arc::ptr_eq(engine.document().graph.as_ref().unwrap(), &evidence));
    assert!(engine.set_evidence(0, evidence).is_err());
    while engine.pending() > 0 {
        engine.advance(16, &CancellationToken::default());
    }
    assert_eq!(engine.counters().evidence_extractions, 0);
}

fn prose_of_len(len: usize) -> String {
    const SENTENCES: [&str; 4] = [
        "Mara walked quickly along the quiet harbor wall. ",
        "The lantern was lit by the old keeper at dusk. ",
        "She said nothing, and the gulls circled slowly overhead. ",
        "Rain fell on the slate roofs of the village. ",
    ];
    let mut text = String::with_capacity(len + 64);
    let mut i = 0;
    while text.len() < len {
        text.push_str(SENTENCES[i % SENTENCES.len()]);
        i += 1;
        if i % 6 == 0 {
            text.push_str("\n\n");
        }
    }
    text.truncate(len);
    text
}

#[test]
fn oversized_text_records_graph_error_and_analysis_still_completes() {
    let limit = narrative_graph::error::TEXT_LIMIT;

    let at_limit = Document::parse("limit", prose_of_len(limit), Format::Plain);
    assert!(at_limit.graph.is_some() && at_limit.graph_error.is_none());

    let source = prose_of_len(limit + 1);
    assert_eq!(source.len(), limit + 1);
    let doc = Document::parse("big", source.clone(), Format::Plain);
    assert!(doc.graph.is_none());
    assert!(doc.graph_error.is_some());

    // A retained engine reads chapters, which stay under the limit.
    let config = AnalysisConfig { extract_evidence: true, ..AnalysisConfig::default() };
    let mut engine =
        AnalysisEngine::from_document(Document::mechanical("big", source, Format::Plain), config, Lexicons::shared())
            .unwrap();
    let token = CancellationToken::default();
    while engine.pending() > 0 {
        engine.advance(64, &token);
    }
    assert!(engine.document().graph.is_none());
    assert!(engine.document().has_evidence() && engine.document().graph_error.is_none());
    let findings = engine.findings(None);
    assert!(findings.iter().any(|f| f.finding.rule == "adverb"), "no mechanical findings");
}

#[test]
fn oversized_text_is_read_in_parts_for_dialogue_and_names() {
    let chapter = "“I saw the lamp, Dorothea,” said Celia.\n\nDorothea walked past Celia to the window.\n\n";
    let chapters = narrative_graph::error::TEXT_LIMIT / chapter.len() + 10;
    let source = chapter.repeat(chapters);
    let doc = Document::parse("long.txt", source.clone(), Format::Plain);
    assert!(doc.graph.is_none() && doc.graph_error.is_some());
    assert_eq!(doc.dialogue.len(), chapters);
    assert!(doc.dialogue.iter().all(|span| span.slice(&source).contains("I saw the lamp")));
    let attributions = analysis::dialogue_tags::attributions(&doc, &Lexicons::shared());
    assert_eq!(attributions.len(), chapters);
    assert!(attributions.iter().all(|a| a.speaker.is_some() && a.speaker == attributions[0].speaker));
    assert!(attributions.iter().all(|a| a.speaker_confidence.is_some()), "a part's speaker chances were dropped");
}

#[test]
fn attributions_carry_each_speaker_chance() {
    let source = "“Come in,” said Celia.\n\n“Thank you,” said Dorothea.\n\n“Sit down,” said Celia.";
    let mut graph = narrative_graph::analyze_document(source, &Default::default()).unwrap();
    let chances = [Some(0.95), Some(0.4), None];
    assert_eq!(graph.dialogue.lines.len(), chances.len());
    for (line, chance) in graph.dialogue.lines.iter_mut().zip(chances) {
        line.confidence = chance;
    }
    let doc = Document::with_graph("test", source, Format::Plain, Arc::new(graph));
    let attributions = analysis::dialogue_tags::attributions(&doc, &Lexicons::shared());
    assert_eq!(attributions.iter().map(|a| a.speaker_confidence).collect::<Vec<_>>(), chances);
}

#[test]
fn a_markup_edit_keeps_dialogue_read_in_parts() {
    let chapter = "“I saw the lamp,” said Celia.\n\n";
    let source = format!("<!-- a -->\n\n{}", chapter.repeat(narrative_graph::error::TEXT_LIMIT / chapter.len() + 1));
    let mut doc = Document::parse("long.md", source, Format::Markdown);
    let before = doc.dialogue.clone();
    assert!(!before.is_empty());
    doc.replace(Span::new(5, 6), "b").unwrap();
    assert_eq!(doc.dialogue, before);
}

/// The CLI skips extraction for these analyses; they must not read names or dialogue evidence.
#[test]
fn evidence_free_analyses_match_without_extraction() {
    let text = "# One\n\nMara walked up the drive. \"I saw the gravel,\" Mara said softly. \
                She felt very tired, perhaps because the door was opened by Ames.\n\n\
                — Are you coming? asked Ames. Mara thought it over. Mara thought it over again.\n\n\
                # Two\n\nThe motel looked old. The old man looked at her. He looked away. \
                \"Really,\" she whispered, \"it is just a piece of cake.\"\n";
    let lex = Lexicons::default();
    for format in [Format::Markdown, Format::Plain] {
        let full = Document::parse("full", text, format);
        let bare = Document::mechanical("full", text, format);
        assert!(full.has_evidence() && !bare.has_evidence());
        let snapshot = |doc: &Document| {
            let finders: [fn(&Document, &Lexicons) -> Vec<bluepencil::analysis::Finding>; 7] = [
                analysis::adverbs::find,
                analysis::cliches::find,
                analysis::filter_words::find,
                analysis::hedges::find,
                analysis::tics::find,
                analysis::nominalization::find,
                analysis::passive::find,
            ];
            format!(
                "{:?}{:?}{:?}{:?}{:?}{:?}{:?}{:?}",
                doc.word_count(),
                analysis::counts::Counts::of(doc),
                analysis::outline::outline(doc),
                analysis::readability::document(doc),
                analysis::rhythm::rhythm(doc, 3, 2, 40),
                analysis::starters::starters(doc, 2),
                analysis::repetition::repeats(doc, &lex, 2, 5, 2),
                (
                    analysis::profile::profile(doc, analysis::profile::Grain::Sentence, &lex),
                    finders.map(|find| find(doc, &lex)),
                ),
            )
        };
        assert_eq!(snapshot(&full), snapshot(&bare), "{format:?}");
    }
}

fn finish(engine: &mut AnalysisEngine) {
    while engine.pending() > 0 {
        assert!(!engine.advance(16, &CancellationToken::default()).resource_limited);
    }
}

/// Distinct paragraphs, so that no chapter is cached by accident of repetition.
fn chaptered_novel(paragraphs: usize) -> String {
    let names = ["Mara", "Ames", "Dorothea", "Celia", "Thomas"];
    let mut source = String::new();
    for i in 0..paragraphs {
        if i % 60 == 0 {
            source.push_str(&format!("# Chapter {}\n\n", i / 60 + 1));
        }
        let (a, b) = (names[i % 5], names[(i / 5) % 5]);
        source.push_str(&format!(
            "{a} counted {i} lanterns along the harbor wall before dusk. “I saw the lantern, {b},” {a} said. \
             The lantern swung above Harrow Creek, and {b} looked at number {i} again.\n\n"
        ));
    }
    source
}

#[test]
fn an_edit_extracts_only_the_chapters_it_touches() {
    let source = chaptered_novel(600);
    let config = AnalysisConfig::default();
    let mut engine =
        AnalysisEngine::new("novel", source.clone(), Format::Markdown, config.clone(), Lexicons::shared()).unwrap();
    finish(&mut engine);
    let all = engine.counters().evidence_extractions;
    assert!(all >= 6, "{all} chapters");

    let edits: [(&str, &str); 6] = [
        ("counted 300 lanterns", "counted 300 small lanterns"),
        ("number 10 again.", "number 10 again.\n\nEdith waited for “the last boat” with Mara."),
        ("# Chapter 4", "Chapter 4"),
        ("“I saw the lantern, Mara,” Celia said", "“I saw the lantern, Mara, Celia said"),
        ("Dorothea counted 2 lanterns", "He counted 2 lanterns"),
        ("number 599 again.", ""),
    ];
    for (from, to) in edits {
        let at = engine.document().source.find(from).expect(from);
        let before = engine.counters().evidence_extractions;
        engine.replace(engine.revision(), Span::new(at, at + from.len()), to).unwrap();
        finish(&mut engine);
        let read = engine.counters().evidence_extractions - before;
        assert!((1..=3).contains(&read), "{from:?} read {read} of {all} chapters");

        let text = engine.document().source.clone();
        let mut fresh =
            AnalysisEngine::new("novel", text.clone(), Format::Markdown, config.clone(), Lexicons::shared()).unwrap();
        finish(&mut fresh);
        let findings = |e: &AnalysisEngine| -> Vec<_> {
            e.findings(None).into_iter().map(|f| (f.finding.rule, f.finding.message, f.finding.span)).collect()
        };
        assert_eq!(findings(&engine), findings(&fresh), "{from:?}");
        let parsed = Document::parse_by_chapter("novel", text, Format::Markdown);
        assert_eq!(engine.document().dialogue, parsed.dialogue, "{from:?}");
    }

    let before = engine.counters().evidence_extractions;
    let moved = "Celia arrived early.\n\n";
    engine.replace(engine.revision(), Span::new(0, 0), moved).unwrap();
    finish(&mut engine);
    assert!(engine.counters().evidence_extractions - before <= 2, "later chapters moved but did not change");
}

#[test]
fn an_edit_during_the_chapter_pass_restarts_it_at_the_new_offsets() {
    let source = chaptered_novel(300);
    let config = AnalysisConfig { diagnostics: vec![bluepencil::Diagnostic::Echoes], ..Default::default() };
    let mut engine =
        AnalysisEngine::new("novel", source, Format::Markdown, config.clone(), Lexicons::shared()).unwrap();
    engine.advance(1, &CancellationToken::default());
    assert!(!engine.document().has_evidence(), "the pass is under way");
    engine.replace(0, Span::new(0, 0), "Mara waited.\n\n").unwrap();
    finish(&mut engine);
    let text = engine.document().source.clone();
    let parsed = Document::parse_by_chapter("novel", text, Format::Markdown);
    assert!(!parsed.dialogue.is_empty());
    assert_eq!(engine.document().dialogue, parsed.dialogue);
}

#[test]
fn a_possessive_name_is_still_a_name() {
    let text = "That morning Elizabeth met Thomas by the gate. The lamp in Elizabeth's window was lit, \
                but the key was not Elizabeth's. Thomas took the lantern, and the other lantern was lost.";
    let doc = Document::parse("test.txt", text, Format::Plain);
    let lex = Lexicons::default();
    let echoed: Vec<_> = analysis::echoes::echoes(&doc, &lex, 40, 4, &Default::default(), false)
        .into_iter()
        .map(|echo| echo.word)
        .collect();
    assert_eq!(echoed, ["lantern"]);
    let overused = analysis::overuse::overused(&[doc], &lex, 1.0, 1);
    assert!(overused.iter().any(|row| row.word == "lantern"));
    assert!(overused.iter().all(|row| !row.word.starts_with("elizabeth")), "{overused:?}");
}

#[test]
fn the_cast_names_speakers_and_the_narrator() {
    use bluepencil::{Cast, Character};
    let source = "“Come in,” said Lizzy.\n\n“Thank you,” I said.";
    let cast = Cast {
        characters: vec![
            Character { name: "Elizabeth Bennet".into(), aliases: vec!["Lizzy".into()], narrator: false },
            Character { name: "Ishmael".into(), aliases: Vec::new(), narrator: true },
        ],
        complete: false,
    };
    let doc = Document::parse_with_cast("test", source, Format::Plain, cast.clone());
    let speakers: Vec<_> = analysis::dialogue_tags::attributions(&doc, &Lexicons::shared())
        .into_iter()
        .map(|a| a.speaker.and_then(|id| cast.name_of(&id).map(str::to_owned)))
        .collect();
    assert_eq!(speakers, [Some("Elizabeth Bennet".to_owned()), Some("Ishmael".to_owned())]);
}

#[test]
fn graph_feedback_checks_the_editor_revision_before_replacing_evidence() {
    let doc = Document::mechanical("editor", "Mara met Inez. “Wait.”", Format::Plain);
    let mut engine = AnalysisEngine::from_document(doc, AnalysisConfig::default(), Lexicons::shared()).unwrap();
    let feedback = narrative_graph::Context::default();
    engine.set_graph_feedback(0, &feedback).unwrap();
    engine.replace(0, Span::new(0, 4), "Nora").unwrap();
    assert!(engine.set_graph_feedback(0, &feedback).is_err());
    engine.set_graph_feedback(1, &feedback).unwrap();
    let graph = engine.document().graph.as_ref().unwrap();
    assert!(graph.characters.iter().any(|character| character.id == "nora"));
}
