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

    let mut masked = Document::mechanical("mask.md", "# 😀\n\nMara said, “Hello.”", Format::Markdown);
    assert!(masked.prose.get(3..4).is_some() && masked.source.get(3..4).is_none());
    let original = read(&masked.prose);
    let mut forged = (*original).clone();
    forged.dialogue.lines[0].tag_span = Some([3, 4]);
    forged.validate_turns(&masked.prose).unwrap();
    let forged = Arc::new(forged);
    assert!(masked.set_graph(forged.clone()).is_err());
    assert!(masked.dialogue.is_empty());
    let mut engine = AnalysisEngine::from_document(masked, AnalysisConfig::default(), Lexicons::shared()).unwrap();
    let stamp = engine.set_graph_document(0, original.clone()).unwrap().graph_stamp;
    let dialogue = engine.document().dialogue.clone();
    assert!(engine.set_graph_document(0, forged).is_err());
    assert_eq!(engine.graph_stamp(), stamp);
    assert!(Arc::ptr_eq(engine.document().graph.as_ref().unwrap(), &original));
    assert_eq!(engine.document().dialogue, dialogue);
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
fn chapter_evidence_preserves_masked_speech_pieces_without_claiming_speakers() {
    let source = "# 🦊\n\nNora was engaged to Dev.\n\n<!-- “No,” said Celia. -->\n\n\
                  “Dev, hurry,” said Nora, “or the café will close.”";
    let doc = Document::parse_by_chapter("scene.md", source, Format::Markdown);
    let attributed = narrative_graph::analyze_names_and_dialogue(&doc.prose, &Default::default()).unwrap();
    let names: Vec<_> = attributed
        .mentions
        .iter()
        .filter(|m| m.kind == narrative_graph::MentionKind::Name)
        .map(|m| doc.prose[m.span[0]..m.span[1]].to_lowercase())
        .collect();
    let observed = analysis::echoes::proper_nouns(&doc);
    assert_eq!(observed, names.iter().map(String::as_str).collect());
    assert!(observed.contains("nora") && observed.contains("dev") && !observed.contains("celia"));
    let turns = &attributed.dialogue;
    assert_eq!(turns.lines.len(), 1);
    assert!(turns.lines[0].speaker.is_some());
    let pieces: Vec<_> = turns.spoken_passages().map(|([a, b], _)| Span::new(a, b)).collect();
    assert_eq!(doc.dialogue, pieces);
    assert_eq!(pieces.iter().map(|&s| doc.text(s)).collect::<Vec<_>>(), ["“Dev, hurry,”", "“or the café will close.”"]);
    assert_eq!(analysis::dialogue::ratio(&doc).dialogue_words, 7);
    let status = doc.evidence_status();
    assert_eq!(status.names, Coverage::Complete);
    assert_eq!(status.speech, Coverage::Complete);
    assert_eq!(status.speakers, Coverage::Pending);
    let tags = analysis::dialogue_tags::attributions(&doc, &Lexicons::shared());
    assert_eq!(tags.len(), pieces.len());
    assert!(tags.iter().all(|a| a.speaker.is_none() && a.speaker_confidence.is_none()));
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
    let graph = Arc::clone(graph);
    let before = engine.graph_stamp();
    let cancelled = feedback.with_cancellation(Arc::new(std::sync::atomic::AtomicBool::new(true)));
    assert!(engine.set_graph_feedback(1, &cancelled).is_err());
    assert_eq!(engine.graph_stamp(), before);
    assert!(Arc::ptr_eq(engine.document().graph.as_ref().unwrap(), &graph));
    assert_eq!(engine.counters().evidence_extractions, 3);
}

#[test]
fn graph_feedback_keeps_the_corrected_speaker_beyond_the_first_section() {
    let limit = narrative_graph::error::TEXT_LIMIT;
    let lead = "🦊.";
    let padding = " ".repeat(limit - lead.len() - 2);
    let quote = "“It is late.”";
    let text =
        format!("{lead}{padding}\n\nNora and Elena met Victor by the gate.\n\n{quote}\n\n“Go home,” said Elena.");
    let start = text.find(quote).unwrap();
    assert!(start > limit);
    let end = start + quote.len();
    let feedback = narrative_graph::Context::default().with_resolved_speakers(vec![narrative_graph::ResolvedSpeaker {
        quote: [start, end],
        speaker: "Nora".into(),
        confidence: 1.0,
    }]);
    let config = AnalysisConfig { diagnostics: vec![Diagnostic::UnclearSpeaker], ..Default::default() };
    let mut engine = AnalysisEngine::new("long", text, Format::Plain, config, Lexicons::shared()).unwrap();
    engine.set_graph_feedback(0, &feedback).unwrap();
    finish(&mut engine);
    let status = engine.evidence_status();
    assert_eq!(status.names, Coverage::Partial);
    assert_eq!(status.speech, Coverage::Partial);
    assert_eq!(status.speakers, Coverage::Partial);
    assert!(status.gaps.iter().any(|g| g.reason == "boundary_context" && g.span.start < limit && g.span.end > limit));
    assert_eq!(assessed(&engine, Diagnostic::UnclearSpeaker), Assessment::Unassessed);
    let rows = analysis::dialogue_tags::attributions(engine.document(), &Lexicons::shared());
    assert_eq!(rows[0].dialogue, Span::new(start, end));
    assert!(rows[0].supplied);
    assert_eq!(rows[0].speaker.as_deref(), Some("nora"));
    assert_eq!(rows[0].speaker_confidence, Some(1.0));
}

use bluepencil::{Coverage, Diagnostic, GraphInput, GraphKey, GraphScope, MeasurementRequest, engine::Assessment};

fn key(engine: &AnalysisEngine) -> GraphKey {
    GraphKey {
        producer: "narrative-graph@0.12.4".into(),
        schema: 1,
        format: engine.document().format,
        language: engine.config().language.clone(),
        projection: "editor-blocks-1".into(),
        context: "initial".into(),
        segmentation: "default".into(),
        options: "reader-1".into(),
        scope: GraphScope::Full,
    }
}

fn hosted(text: &str, format: Format, diagnostics: Vec<Diagnostic>) -> AnalysisEngine {
    let config = AnalysisConfig { extract_evidence: false, diagnostics, ..Default::default() };
    AnalysisEngine::new("hosted", text, format, config, Lexicons::shared()).unwrap()
}

fn read(text: &str) -> Arc<narrative_graph::DocumentAnalysis> {
    Arc::new(narrative_graph::analyze_document(text, &Default::default()).unwrap())
}

fn assessed(e: &AnalysisEngine, diagnostic: Diagnostic) -> Assessment {
    e.status().into_iter().find(|s| s.diagnostic == diagnostic).unwrap().assessment
}

fn findings(e: &AnalysisEngine) -> Vec<(&'static str, Span)> {
    e.findings(None).into_iter().map(|f| (f.finding.rule, f.finding.span)).collect()
}

#[test]
fn guarded_install_is_atomic_and_rejects_same_length_and_obsolete_reads() {
    let source = "# One\n\n😀 Mara said, “The café is quiet.” She walked slowly.";
    let mut e =
        hosted(source, Format::Markdown, vec![Diagnostic::Adverbs, Diagnostic::DialogueTags, Diagnostic::Usage]);
    let prose = e.document().prose.clone();
    let key = key(&e);
    let previous = GraphKey { producer: "narrative-graph@0.12.3".into(), ..key.clone() };
    let reject_previous = |e: &mut AnalysisEngine| {
        let before = serde_json::to_value(e.snapshot(None)).unwrap();
        let pending = e.pending();
        let error = e.expect_graph(e.graph_stamp(), previous.clone()).unwrap_err();
        assert_eq!(error, "incompatible Narrative Graph product");
        assert_eq!(serde_json::to_value(e.snapshot(None)).unwrap(), before);
        assert_eq!(e.pending(), pending);
    };
    let first = e.graph_stamp();
    let request = e.expect_graph(first, key.clone()).unwrap().graph_stamp;
    reject_previous(&mut e);
    let document = read(&prose);
    let full = || GraphInput::Full(document.clone());
    assert!(e.supply_graph(first, &key, &prose, full()).is_err());
    assert!(e.supply_graph(request, &key, source, full()).is_err());
    assert!(e.supply_graph(request, &key, &prose.replace("Mara", "Nora"), full()).is_err());
    for changed in [
        previous.clone(),
        GraphKey { schema: 2, ..key.clone() },
        GraphKey { options: "other".into(), ..key.clone() },
        GraphKey { context: "correction".into(), ..key.clone() },
        GraphKey { projection: "different".into(), ..key.clone() },
        GraphKey { segmentation: "different".into(), ..key.clone() },
        GraphKey { format: Format::Plain, ..key.clone() },
        GraphKey { language: "fr".into(), ..key.clone() },
        GraphKey { scope: GraphScope::NamesAndDialogue, ..key.clone() },
    ] {
        assert!(e.supply_graph(request, &changed, &prose, full()).is_err());
    }
    assert_eq!(e.graph_stamp(), request);
    assert!(e.set_graph_document(0, document.clone()).is_err());
    let attached = e.supply_graph(request, &key, &prose, full()).unwrap();
    assert_eq!(attached.evidence.speakers, Coverage::Complete);
    assert!(attached.pending > 0);
    reject_previous(&mut e);
    let before = serde_json::to_value(e.snapshot(None)).unwrap();
    let cut = prose.find('😀').unwrap() + 1;
    let mutations: [fn(&mut narrative_graph::DialogueLine, usize); 9] = [
        |line, cut| line.tag_span = Some([cut, cut + 1]),
        |line, _| line.tag_span = Some(line.spoken_spans[0]),
        |line, _| line.confidence = Some(f32::NAN),
        |line, _| line.listener_confidence = Some(1.1),
        |line, _| line.spoken_spans.push(line.spoken_spans[0]),
        |line, _| line.spoken_spans[0][1] = usize::MAX,
        |line, _| line.spoken_spans[0][0] = line.spoken_spans[0][1],
        |line, _| line.spoken_spans[0][0] = 0,
        |line, _| line.span.swap(0, 1),
    ];
    for mutate in mutations {
        let mut corrupt = (*document).clone();
        mutate(&mut corrupt.dialogue.lines[0], cut);
        assert!(e.supply_graph(attached.graph_stamp, &key, &prose, GraphInput::Full(Arc::new(corrupt))).is_err());
        assert_eq!(serde_json::to_value(e.snapshot(None)).unwrap(), before);
        assert_eq!(e.pending(), attached.pending);
        assert!(Arc::ptr_eq(e.document().graph.as_ref().unwrap(), &document));
    }
    let noop = e.supply_graph(attached.graph_stamp, &key, &prose, full()).unwrap();
    assert_eq!(noop.graph_stamp, attached.graph_stamp);
    assert!(noop.added.is_empty() && noop.removed.is_empty());
    finish(&mut e);
    let updated = GraphKey { context: "corrected".into(), ..key.clone() };
    let next = e.expect_graph(e.graph_stamp(), updated.clone()).unwrap();
    assert!(e.clear_graph(attached.graph_stamp).is_err());
    assert!(e.supply_graph(attached.graph_stamp, &key, &prose, full()).is_err());
    assert_eq!(e.evidence_status().speech, Coverage::Pending);
    e.supply_graph(next.graph_stamp, &updated, &prose, full()).unwrap();
    let stamp = e.graph_stamp();
    e.replace(0, Span::new(2, 5), "Two").unwrap();
    assert_eq!(e.document().prose, prose);
    assert!(e.document().dialogue.is_empty());
    let current = e.expect_graph(e.graph_stamp(), updated.clone()).unwrap();
    assert!(e.supply_graph(stamp, &updated, &prose, full()).is_err());
    e.supply_graph(current.graph_stamp, &updated, &prose, full()).unwrap();
    let at = prose.find("Mara").unwrap();
    e.replace(1, Span::new(at, at + 4), "Nora").unwrap();
    e.replace(2, Span::new(at, at + 4), "Mara").unwrap();
    assert!(e.supply_graph(current.graph_stamp, &updated, &prose, full()).is_err());
    finish(&mut e);
    assert_eq!(e.counters().evidence_extractions, 0);
    assert_eq!(assessed(&e, Diagnostic::DialogueTags), Assessment::Unassessed);
}

#[test]
fn supplied_name_corrections_reclassify_echoes_without_text_edits() {
    for (language, text, name, other, distance, unit) in [
        ("en", "I saw Mara by the lantern. Rain hid Mara near another lantern.", "Mara", "lantern", 6, "words"),
        ("zh-Hant", "風送李明過山谷。雨伴李明入山谷。", "李明", "山谷", 7, "characters"),
    ] {
        let config = AnalysisConfig {
            diagnostics: vec![Diagnostic::Echoes],
            extract_evidence: false,
            language: language.into(),
            character_echoes: language == "zh-Hant",
            ..Default::default()
        };
        let mut e = AnalysisEngine::new("hosted", text, Format::Plain, config, Lexicons::shared()).unwrap();
        let key = GraphKey { scope: GraphScope::NamesAndDialogue, ..key(&e) };
        let options = narrative_graph::Options {
            language: narrative_graph::Language::from_tag(language).unwrap(),
            aliases: [(name.to_owned(), "person".to_owned())].into(),
            ..Default::default()
        };
        let mut named = narrative_graph::analyze_names_and_dialogue(text, &options).unwrap();
        named.mentions.retain(|m| m.kind == narrative_graph::MentionKind::Name && &text[m.span[0]..m.span[1]] == name);
        assert!(!named.mentions.is_empty());
        let mut unnamed = named.clone();
        unnamed.mentions.clear();
        let named = GraphInput::NamesAndDialogue(Arc::new(named));
        let unnamed = GraphInput::NamesAndDialogue(Arc::new(unnamed));
        let echo = |word: &str| {
            let first = text.find(word).unwrap();
            let second = text.rfind(word).unwrap();
            (
                format!("echo: \"{}\" repeated within {distance} {unit}", word.to_lowercase()),
                Some(Span::new(first, first + word.len())),
                Span::new(second, second + word.len()),
            )
        };
        let expected = [echo(name), echo(other)];
        let supply = |e: &mut AnalysisEngine, read: &GraphInput, expected: &[_]| {
            e.supply_graph(e.graph_stamp(), &key, text, read.clone()).unwrap();
            finish(e);
            assert_eq!(assessed(e, Diagnostic::Echoes), Assessment::Finalized);
            let actual: Vec<_> =
                e.findings(None).into_iter().map(|f| (f.finding.message, f.related, f.finding.span)).collect();
            assert_eq!(actual.as_slice(), expected);
        };
        e.expect_graph(e.graph_stamp(), key.clone()).unwrap();
        supply(&mut e, &unnamed, &expected);
        supply(&mut e, &named, &expected[1..]);
        supply(&mut e, &unnamed, &expected);
        e.clear_graph(e.graph_stamp()).unwrap();
        finish(&mut e);
        assert_eq!(assessed(&e, Diagnostic::Echoes), Assessment::Unassessed);
        assert!(e.findings(None).is_empty());
        e.expect_graph(e.graph_stamp(), key.clone()).unwrap();
        supply(&mut e, &named, &expected[1..]);
        assert_eq!(e.revision(), 0);
        assert_eq!(e.counters().evidence_extractions, 0);
    }
}

#[test]
fn speech_corrections_reweight_reviews_and_replace_only_dependent_usage() {
    let text = "Four birds. Two dogs. I saw 3 cats. “She could of gone slowly,” Mara said. They recieved it.";
    let selected = vec![Diagnostic::Adverbs, Diagnostic::Usage, Diagnostic::DialogueTags];
    let mut e = hosted(text, Format::Plain, selected.clone());
    let key = key(&e);
    e.expect_graph(e.graph_stamp(), key.clone()).unwrap();
    finish(&mut e);
    let request = MeasurementRequest {
        readability: Some(analysis::readability::ReadabilityMethod::Lens),
        editor: true,
        speech: true,
        ..Default::default()
    };
    let base = e.selected_measurements(&request).unwrap();
    assert!(base.speech.is_none());
    let local = e.findings(None);
    let adverb = local.iter().find(|f| f.finding.rule == "adverb").unwrap().id;
    let numeral = local.iter().find(|f| f.finding.rule == "numeral").unwrap().id;
    assert_eq!(assessed(&e, Diagnostic::Usage), Assessment::Incomplete);
    assert!(!local.iter().any(|f| f.finding.rule == "homonym"));
    let spelling =
        |e: &AnalysisEngine| e.grammar(50, &Default::default(), None, &CancellationToken::default()).unwrap().0;
    let words = spelling(&e);
    assert!(words.iter().any(|f| f.span.slice(text) == "recieved" && f.replacements.contains(&"received".into())));
    let review = |e: &AnalysisEngine| {
        let dismissed = bluepencil::dismiss::Dismissed::default();
        let f = bluepencil::review::findings(e, &dismissed, 0, None).into_iter().find(|f| f.id == adverb).unwrap();
        bluepencil::review::confidence(e.document(), &dismissed, &f)
    };
    let graph = read(text);
    let mut narration = (*graph).clone();
    narration.dialogue.lines.clear();
    narration.story.voices.clear();
    let narration = Arc::new(narration);
    let counters = e.counters().clone();
    let bind = |e: &mut AnalysisEngine, g| {
        let delta = e.supply_graph(e.graph_stamp(), &key, text, GraphInput::Full(g)).unwrap();
        finish(e);
        delta
    };
    bind(&mut e, narration.clone());
    assert_eq!(assessed(&e, Diagnostic::Usage), Assessment::Finalized);
    let modal = e.findings(None).into_iter().find(|f| f.finding.span.slice(text) == "could of").unwrap();
    let narrated = review(&e);
    let delta = bind(&mut e, graph.clone());
    assert_eq!(delta.removed, [modal.id]);
    assert!(review(&e) < narrated);
    assert_eq!(e.selected_measurements(&request).unwrap().speech.unwrap().dialogue_words, 5);
    assert_eq!(e.grammar(50, &Default::default(), None, &CancellationToken::default()).unwrap().0, words);
    assert_eq!(e.selected_measurements(&request).unwrap().readability, base.readability);
    assert_eq!(e.selected_measurements(&request).unwrap().editor, base.editor);
    let mut fresh = hosted(text, Format::Plain, selected);
    fresh.expect_graph(fresh.graph_stamp(), key.clone()).unwrap();
    bind(&mut fresh, graph);
    assert_eq!(findings(&e), findings(&fresh));
    bind(&mut e, narration);
    let withdrawn = e.clear_graph(e.graph_stamp()).unwrap();
    assert_eq!(withdrawn.removed.len(), 1);
    assert_eq!(withdrawn.evidence.speech, Coverage::Pending);
    assert!(e.document().dialogue.is_empty());
    let duplicate = e.clear_graph(withdrawn.graph_stamp).unwrap();
    assert!(duplicate.removed.is_empty() && duplicate.added.is_empty());
    assert_eq!(duplicate.graph_stamp, withdrawn.graph_stamp);
    finish(&mut e);
    assert_eq!(assessed(&e, Diagnostic::Usage), Assessment::Incomplete);
    assert_eq!(
        e.findings(None).iter().map(|f| f.id).collect::<std::collections::BTreeSet<_>>(),
        [adverb, numeral].into()
    );
    assert_eq!(e.counters().retokenized_words, counters.retokenized_words);
    assert_eq!(e.counters().local_paragraphs, counters.local_paragraphs);
    assert_eq!(e.counters().rescanned_bytes, counters.rescanned_bytes);
    assert_eq!(e.counters().evidence_extractions, 0);
}

#[test]
fn lean_reads_and_section_gaps_cannot_establish_complete_speaker_coverage() {
    let text = "“Wait,” Celia said.\n\n“Why?”\n\nThe fog was thick. “Now.”";
    let mut e =
        hosted(text, Format::Plain, vec![Diagnostic::Echoes, Diagnostic::UnclearSpeaker, Diagnostic::DialogueTags]);
    let key = key(&e);
    let lean = GraphInput::NamesAndDialogue(Arc::new(
        narrative_graph::analyze_names_and_dialogue(text, &Default::default()).unwrap(),
    ));
    let guard = e.expect_graph(e.graph_stamp(), key.clone()).unwrap().graph_stamp;
    assert!(e.supply_graph(guard, &key, text, lean.clone()).is_err());
    let lean_key = GraphKey { scope: GraphScope::NamesAndDialogue, ..key.clone() };
    e.expect_graph(guard, lean_key.clone()).unwrap();
    e.supply_graph(e.graph_stamp(), &lean_key, text, lean).unwrap();
    finish(&mut e);
    assert!(e.document().has_evidence());
    assert!(e.document().graph.is_none());
    assert_eq!(e.evidence_status().speakers, Coverage::Pending);
    assert_eq!(assessed(&e, Diagnostic::DialogueTags), Assessment::Finalized);
    assert_eq!(assessed(&e, Diagnostic::UnclearSpeaker), Assessment::Unassessed);
    assert!(
        analysis::dialogue_tags::attributions(e.document(), &Lexicons::shared()).iter().all(|a| a.speaker.is_none())
    );
    let read = narrative_graph::analyze_long_document_in(
        text,
        &Default::default(),
        &Default::default(),
        &[],
        narrative_graph::ReadLimits { section_bytes: 24, max_sections: 2 },
    )
    .unwrap();
    assert!(read.gaps.iter().any(|g| g.reason == narrative_graph::GapKind::SectionBudget));
    let gaps = read.gaps.clone();
    e.expect_graph(e.graph_stamp(), key.clone()).unwrap();
    e.supply_graph(e.graph_stamp(), &key, text, read.into()).unwrap();
    finish(&mut e);
    let status = e.evidence_status();
    assert_eq!(status.names, Coverage::Partial);
    assert_eq!(status.speech, Coverage::Partial);
    assert_eq!(status.speakers, Coverage::Partial);
    assert!(status.gaps.iter().map(|g| [g.span.start, g.span.end]).eq(gaps.iter().map(|g| g.span)));
    assert!(e.status().iter().all(|s| s.assessment == Assessment::Unassessed));
    assert_eq!(e.counters().evidence_extractions, 0);
}

#[test]
fn a_pending_chapter_pass_cannot_overwrite_supplied_or_withdrawn_evidence() {
    let text = "Mara saw Jane. “Stay,” Mara said. The lantern lit the lantern.";
    let config =
        AnalysisConfig { diagnostics: vec![Diagnostic::Echoes, Diagnostic::DialogueTags], ..Default::default() };
    let mut e = AnalysisEngine::new("test", text, Format::Plain, config, Lexicons::shared()).unwrap();
    e.advance(1, &CancellationToken::default());
    assert_eq!(e.counters().evidence_extractions, 1);
    assert!(!e.document().has_evidence());
    let mut graph = (*read(text)).clone();
    graph.dialogue.lines.clear();
    graph.mentions.clear();
    let graph = Arc::new(graph);
    e.set_graph_document(0, graph.clone()).unwrap();
    finish(&mut e);
    assert!(Arc::ptr_eq(e.document().graph.as_ref().unwrap(), &graph));
    assert!(e.document().dialogue.is_empty());
    assert!(analysis::echoes::proper_nouns(e.document()).is_empty());
    assert_eq!(e.evidence_status().speech, Coverage::Complete);
    let stamp = e.graph_stamp();
    e.clear_graph(stamp).unwrap();
    finish(&mut e);
    assert_eq!(e.counters().evidence_extractions, 1);
    assert_eq!(assessed(&e, Diagnostic::Echoes), Assessment::Unassessed);
    e.replace(0, Span::new(0, 4), "Nora").unwrap();
    let token = CancellationToken::default();
    token.cancel();
    assert!(e.advance(16, &token).cancelled);
    e.advance(1, &CancellationToken::default());
    e.clear_graph(e.graph_stamp()).unwrap();
    finish(&mut e);
    assert_eq!(e.evidence_status().speech, Coverage::Pending);
    assert_eq!(e.counters().evidence_extractions, 2);
    assert!(e.document().dialogue.is_empty());
    assert!(analysis::echoes::proper_nouns(e.document()).is_empty());

    let input = key(&e);
    let prose = e.document().prose.clone();
    let request = e.expect_graph(e.graph_stamp(), input.clone()).unwrap();
    e.supply_graph(request.graph_stamp, &input, &prose, GraphInput::Full(read(&prose))).unwrap();
    finish(&mut e);
    assert_eq!(assessed(&e, Diagnostic::Echoes), Assessment::Finalized);
    e.replace(e.revision(), Span::new(0, 4), "Mara").unwrap();
    finish(&mut e);
    assert_eq!(assessed(&e, Diagnostic::Echoes), Assessment::Unassessed);
    assert_eq!(e.counters().evidence_extractions, 2);
}

#[test]
fn selected_speech_keeps_enclosing_turns_and_clips_only_the_counted_words() {
    let text = "Outside.\n“Before ‘café’ after.”\nQuiet.";
    let first = text.find("Before").unwrap();
    let inner = text.find("café").unwrap();
    let after = text.find("after").unwrap();
    let outer = Span::new(first, after + "after.".len());
    let nested = Span::new(inner, inner + "café".len());
    let mut graph = (*read("")).clone();
    let mut line = read("“Come here.”").dialogue.lines[0].clone();
    for spoken in [outer, nested] {
        line.span = [spoken.start, spoken.end];
        line.spoken_spans = vec![line.span];
        graph.dialogue.lines.push(line.clone());
    }
    let engine_config = AnalysisConfig { extract_evidence: false, ..Default::default() };
    let starts = text.match_indices('\n').map(|(at, _)| at + 1).collect();
    let mut engine =
        AnalysisEngine::with_blocks("blocks", text.into(), starts, engine_config, Lexicons::shared()).unwrap();
    engine.set_graph_document(0, Arc::new(graph)).unwrap();
    for (range, expected, words) in [
        (Span::new(0, first), vec![], 0),
        (Span::new(inner, inner), vec![], 0),
        (nested, vec![outer, nested], 1),
        (Span::new(nested.end, outer.end), vec![outer], 1),
        (Span::new(outer.end, text.len()), vec![], 0),
        (Span::new(0, text.len()), vec![outer, nested], 3),
    ] {
        let request = MeasurementRequest { range: Some(range), speech: true, ..Default::default() };
        let measured = engine.selected_measurements(&request).unwrap();
        let spans: Vec<_> = measured.attributions.unwrap().iter().map(|a| a.dialogue).collect();
        assert_eq!(spans, expected, "{range:?}");
        assert_eq!(measured.speech.unwrap().dialogue_words, words, "{range:?}");
    }
    assert_eq!(engine.counters().evidence_extractions, 0);
}

#[test]
fn supported_interrupted_turns_preserve_reporting_anchors_and_abstentions() {
    let text = "“Where do you work?” Ada asked.\n\n“At the Archive,” Ben said, “for nine years.”";
    let mut graph = (*read(text)).clone();
    let turn = &graph.dialogue.lines[1];
    assert_eq!(turn.spoken_spans.len(), 2);
    let tag = turn.tag_span.unwrap();
    let supported = graph.supported_turns().nth(1).unwrap().speaker.unwrap().to_owned();
    let pieces = turn.spoken_spans.clone();
    let mut e = hosted(
        text,
        Format::Plain,
        vec![Diagnostic::DialogueTags, Diagnostic::Usage, Diagnostic::Echoes, Diagnostic::UnclearSpeaker],
    );
    let observations = |e: &AnalysisEngine| analysis::dialogue_tags::attributions(e.document(), &Lexicons::shared());
    e.set_graph_document(0, Arc::new(graph.clone())).unwrap();
    let rows = observations(&e);
    assert_eq!(rows.len(), 3);
    for (attribution, piece) in rows[1..].iter().zip(pieces) {
        assert_eq!(attribution.dialogue, Span::new(piece[0], piece[1]));
        assert_eq!(attribution.reporting, Some(Span::new(tag[0], tag[1])));
        assert_eq!(attribution.speaker.as_deref(), Some(supported.as_str()));
        assert!(!e.document().overlaps_dialogue(attribution.reporting.unwrap()));
    }
    assert_eq!(rows[1].turn, rows[2].turn);
    finish(&mut e);
    let before = e.counters().clone();
    graph.dialogue.lines[1].confidence = Some(0.15);
    graph.dialogue.lines[1].listener = Some("ada".to_owned());
    graph.dialogue.lines[1].listener_confidence = Some(1.0);
    let correction = e.set_graph_document(0, Arc::new(graph.clone())).unwrap();
    assert_eq!(assessed(&e, Diagnostic::Usage), Assessment::Finalized);
    assert_eq!(assessed(&e, Diagnostic::DialogueTags), Assessment::Finalized);
    assert_eq!(assessed(&e, Diagnostic::Echoes), Assessment::Finalized);
    assert_eq!(correction.pending, 1);
    finish(&mut e);
    assert_eq!(e.counters().global_passes, before.global_passes);
    assert_eq!(e.counters().echo_paragraphs, before.echo_paragraphs);
    assert_eq!(e.counters().retokenized_words, before.retokenized_words);
    assert!(observations(&e)[1..].iter().all(|p| p.speaker.is_none() && p.speaker_confidence == Some(0.15)));
    graph.dialogue.lines[1].speaker = None;
    graph.dialogue.lines[1].confidence = None;
    e.set_graph_document(0, Arc::new(graph)).unwrap();
    assert!(observations(&e)[1..].iter().all(|p| p.speaker.is_none() && p.speaker_confidence.is_none()));
    let text = "Mara said, “Come here.”";
    let mut graph = (*read(text)).clone();
    let mut doc = Document::mechanical("voice", text, Format::Plain);
    for mode in [
        narrative_graph::VoiceMode::DirectWriting,
        narrative_graph::VoiceMode::DirectThought,
        narrative_graph::VoiceMode::NonDialogue,
    ] {
        graph.story.voices[0].mode = mode;
        doc.set_graph(Arc::new(graph.clone())).unwrap();
        assert!(doc.dialogue.is_empty());
        assert!(analysis::dialogue_tags::attributions(&doc, &Lexicons::shared()).is_empty());
    }
    graph.story.voices.push(graph.story.voices[0].clone());
    graph.story.voices[0].mode = narrative_graph::VoiceMode::DirectSpeech;
    doc.set_graph(Arc::new(graph)).unwrap();
    assert!(doc.dialogue.is_empty());
}

#[test]
fn correction_and_cast_changes_keep_mechanical_work_but_revoke_names() {
    let text = "Éva saw Hugo. “Leave now.” She walked quickly.";
    let start = text.find("Leave now.").unwrap();
    let context = narrative_graph::Context::default().with_resolved_speakers(vec![narrative_graph::ResolvedSpeaker {
        quote: [start, start + "Leave now.".len()],
        speaker: "Éva".into(),
        confidence: 1.0,
    }]);
    let graph = Arc::new(narrative_graph::analyze_document_in(text, &Default::default(), &context).unwrap());
    let mut e = hosted(text, Format::Plain, vec![Diagnostic::Adverbs, Diagnostic::Echoes, Diagnostic::UnclearSpeaker]);
    let key = key(&e);
    e.expect_graph(e.graph_stamp(), key.clone()).unwrap();
    let bound = e.supply_graph(e.graph_stamp(), &key, text, GraphInput::Full(graph.clone())).unwrap().graph_stamp;
    finish(&mut e);
    let attributions = analysis::dialogue_tags::attributions(e.document(), &Lexicons::shared());
    assert!(attributions[0].supplied && attributions[0].speaker.is_some());
    let id = e.findings(None).into_iter().find(|f| f.finding.rule == "adverb").unwrap().id;
    let counters = e.counters().clone();
    let mut config = e.config().clone();
    config.cast.characters.push(bluepencil::Character {
        name: "Eva".into(),
        aliases: vec!["Éva".into()],
        narrator: false,
    });
    e.configure(config.clone()).unwrap();
    assert!(e.supply_graph(bound, &key, text, GraphInput::Full(graph.clone())).is_err());
    assert!(e.clear_graph(bound).is_err());
    finish(&mut e);
    assert_eq!(e.findings(None)[0].id, id);
    assert_eq!(e.counters().local_paragraphs, counters.local_paragraphs);
    assert_eq!(e.counters().retokenized_words, counters.retokenized_words);
    assert!(e.document().graph.is_none() && e.document().dialogue.is_empty());
    assert!(analysis::echoes::proper_nouns(e.document()).is_empty());
    assert_eq!(assessed(&e, Diagnostic::Echoes), Assessment::Unassessed);
    assert_eq!(assessed(&e, Diagnostic::UnclearSpeaker), Assessment::Unassessed);
    let preloaded = Document::with_graph("old", text, Format::Plain, graph.clone());
    let mut foreign = AnalysisEngine::from_document(preloaded, config.clone(), Lexicons::shared()).unwrap();
    assert!(foreign.document().graph.is_none());
    config.language = "tr".into();
    foreign.configure(config).unwrap();
    assert_eq!(foreign.evidence_status().speech, Coverage::Unsupported);
    assert!(foreign.set_evidence(0, graph).is_err());
    assert!(foreign.set_graph_feedback(0, &context).is_err());
    assert_eq!(foreign.counters().evidence_extractions, 0);
    assert_eq!(e.counters().evidence_extractions, 0);
}

#[test]
fn full_standalone_speaker_clarity_and_fountain_withdrawal() {
    let text = "“Is anybody there?”\n\n“Hello?”";
    let config = AnalysisConfig { diagnostics: vec![Diagnostic::UnclearSpeaker], ..Default::default() };
    let mut e = AnalysisEngine::new("speaker", text, Format::Plain, config, Lexicons::shared()).unwrap();
    finish(&mut e);
    assert_eq!(e.counters().evidence_extractions, 1);
    assert_eq!(e.evidence_status().speakers, Coverage::Complete);
    assert_eq!(assessed(&e, Diagnostic::UnclearSpeaker), Assessment::Finalized);
    assert_eq!(findings(&e).len(), 1);
    assert_eq!(findings(&e)[0].0, "unclear-speaker");
    let cleared = e.clear_graph(e.graph_stamp()).unwrap();
    assert_eq!(cleared.removed.len(), 1);
    finish(&mut e);
    assert_eq!(assessed(&e, Diagnostic::UnclearSpeaker), Assessment::Unassessed);
    let mut script = hosted(
        "INT. ROOM - DAY\n\nMARA\nI could of gone.\n\nShe shuts the door.",
        Format::Fountain,
        vec![Diagnostic::Usage],
    );
    let original = script.document().dialogue.clone();
    assert!(!original.is_empty());
    script.set_graph_document(0, read(&script.document().prose)).unwrap();
    script.clear_graph(script.graph_stamp()).unwrap();
    finish(&mut script);
    assert_eq!(script.document().dialogue, original);
    assert_eq!(assessed(&script, Diagnostic::Usage), Assessment::Finalized);
    assert!(findings(&script).is_empty());
}

#[test]
fn unbroken_oversized_chapter_reports_the_split_instead_of_silently_skipping_it() {
    let source = "é".repeat(narrative_graph::error::TEXT_LIMIT / 2 + 1);
    let mut e = AnalysisEngine::new(
        "long",
        source.clone(),
        Format::Plain,
        AnalysisConfig { diagnostics: vec![Diagnostic::DialogueTags], ..Default::default() },
        Lexicons::shared(),
    )
    .unwrap();
    finish(&mut e);
    assert_eq!(e.evidence_status().speech, Coverage::Partial);
    let gap = e.evidence_status().gaps[0];
    assert_eq!(gap.reason, "split_token");
    assert_eq!(gap.span.slice(&source), source);
    assert_eq!(assessed(&e, Diagnostic::DialogueTags), Assessment::Unassessed);
    assert_eq!(e.counters().evidence_extractions, 1);
}
