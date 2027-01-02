//! Immutable selections over the current revision. Every returned range is in source bytes.
use super::{AnalysisEngine, Assessment, CancellationToken, Diagnostic, RuleStatus, TrackedFinding};
#[cfg(feature = "harper")]
use crate::analysis::harper::{BlockMarks, CheckError, EnglishChecker, GrammarMark};
use crate::analysis::{
    counts::Counts,
    dialogue, dialogue_tags, echoes, grammar,
    readability::{self, ReadabilityAnalysis, ReadabilityMethod},
    repetition::{self, LensEcho, Repeat, RepetitionIndex},
    rhythm,
};
use crate::text::{paragraph, tokenize};
use crate::{Format, Span};
use serde::{Deserialize, Serialize};

/// Counts always follow BluePencil's lexical policy. Set `editor` for block and CJK counts.
/// Sentence and word ranges follow the requested readability method, defaulting to BluePencil.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct MeasurementRequest {
    pub range: Option<Span>,
    pub readability: Option<ReadabilityMethod>,
    pub words: bool,
    pub sentences: bool,
    pub paragraphs: bool,
    pub editor: bool,
    pub rhythm: bool,
    pub repetition: bool,
    /// Restrict phrases to a word window. With character echoes enabled, Chinese prose
    /// also supports nearby repetitions of Han characters.
    pub nearby_window: Option<usize>,
    pub lens_echoes: bool,
    pub speech: bool,
    pub findings: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SelectedMeasurements {
    pub schema: u32,
    pub revision: u64,
    pub sequence: u64,
    pub format: Format,
    pub language: String,
    pub range: Span,
    pub counts: Counts,
    #[cfg(feature = "graph")]
    pub graph_stamp: crate::GraphStamp,
    #[cfg(feature = "graph")]
    pub evidence: crate::EvidenceStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub readability: Option<ReadabilityAnalysis>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<Vec<Span>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sentences: Option<Vec<Span>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paragraphs: Option<Vec<Span>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editor: Option<paragraph::EditorCounts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rhythm: Option<rhythm::Rhythm>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repetition: Option<Vec<Repeat>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repetition_status: Option<Assessment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lens_echoes: Option<Vec<LensEcho>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speech: Option<dialogue::DialogueRatio>,
    /// Whole-document attribution context for pieces touching the selection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attributions: Option<Vec<dialogue_tags::Attribution>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub findings: Option<Vec<TrackedFinding>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<Vec<RuleStatus>>,
}

impl AnalysisEngine {
    /// Project requested values without advancing the queue or reading Graph. A subrange is
    /// measured as a separate excerpt of the masked prose. Findings retain document context.
    ///
    /// # Errors
    /// Rejects invalid UTF-8 source ranges and inconsistent repetition options.
    pub fn selected_measurements(&self, request: &MeasurementRequest) -> Result<SelectedMeasurements, &'static str> {
        if let Some(window) = request.nearby_window
            && (!request.repetition || window == 0)
        {
            return Err("a positive word window requires repetition");
        }
        let whole = Span::new(0, self.doc.source.len());
        let range = request.range.unwrap_or(whole);
        let excerpt;
        let doc = if range == whole {
            &self.doc
        } else {
            excerpt = self.doc.excerpt(range)?;
            &excerpt
        };
        let config = &self.config;
        let absolute = |s: Span| Span::new(range.start + s.start, range.start + s.end);
        let english = Diagnostic::Agreement.supports(&config.language);
        let lens = request.readability == Some(ReadabilityMethod::Lens);
        let readability = request.readability.map(|method| {
            let mut report = readability::measure(doc, method, english);
            for sentence in &mut report.smog.sampled_sentences {
                *sentence = absolute(*sentence);
            }
            report
        });
        let rhythm = (request.rhythm && Diagnostic::Rhythm.supports(&config.language)).then(|| {
            let mut rhythm = rhythm::rhythm(doc, config.rhythm_run, config.rhythm_tolerance, config.long_sentence);
            for finding in &mut rhythm.findings {
                finding.span = absolute(finding.span);
            }
            rhythm
        });
        let lens_echoes = (request.lens_echoes && english).then(|| {
            let mut echoes = repetition::lens_echoes(doc);
            for echo in &mut echoes {
                echo.context = absolute(echo.context);
                for span in &mut echo.spans {
                    *span = absolute(*span);
                }
            }
            echoes
        });
        let mut repeats = None;
        let repetition_status = request.repetition.then(|| {
            let nearby_characters =
                request.nearby_window.is_some() && config.character_echoes && echoes::character_pairs(&config.language);
            if !(nearby_characters || Diagnostic::Repetition.supports(&config.language))
                || (request.nearby_window.is_some() && !config.echo_dialogue && !self.doc.complete_speech())
            {
                return Assessment::Unassessed;
            }
            let local;
            let index = if let Some(index) = self.repetition.as_ref().filter(|_| range == whole) {
                if doc.paragraphs.iter().any(|p| !index.contains(p.id)) {
                    return Assessment::Incomplete;
                }
                index
            } else {
                let mut index = RepetitionIndex::new(config.repeat_min, config.repeat_max);
                for paragraph in &doc.paragraphs {
                    index.insert(paragraph);
                }
                local = index;
                &local
            };
            let lex = self.view.as_deref().unwrap_or(&self.lex);
            let mut found = match request.nearby_window {
                None => index.repeats(doc, lex, config.repeat_count),
                Some(window) => index.nearby_repeats(doc, lex, config.repeat_count, window, config.echo_dialogue),
            };
            for repeat in &mut found {
                for span in &mut repeat.spans {
                    *span = absolute(*span);
                }
            }
            repeats = Some(found);
            Assessment::Finalized
        });
        let speech = request.speech && self.doc.complete_speech();
        Ok(SelectedMeasurements {
            schema: 1,
            revision: self.revision,
            sequence: self.sequence,
            format: self.doc.format,
            language: config.language.clone(),
            range,
            counts: Counts::of(doc),
            #[cfg(feature = "graph")]
            graph_stamp: self.graph_stamp(),
            #[cfg(feature = "graph")]
            evidence: self.evidence_status(),
            readability,
            sentences: request.sentences.then(|| {
                if lens {
                    readability::lens_sentences(doc).iter().copied().map(absolute).collect()
                } else {
                    doc.sentences().map(|s| absolute(s.span)).collect()
                }
            }),
            words: request.words.then(|| {
                if lens {
                    tokenize::alphabetic_words(&doc.prose).map(absolute).collect()
                } else {
                    doc.words().map(|word| absolute(word.span)).collect()
                }
            }),
            paragraphs: request.paragraphs.then(|| doc.paragraphs.iter().map(|p| absolute(p.span)).collect()),
            editor: request.editor.then(|| paragraph::editor_counts(doc)),
            rhythm,
            lens_echoes,
            repetition: repeats,
            repetition_status,
            speech: speech.then(|| dialogue::ratio(doc)),
            attributions: speech.then(|| dialogue_tags::attributions_in(&self.doc, &self.lex, range)),
            findings: request.findings.then(|| self.findings(Some(range))),
            status: request.findings.then(|| self.status()),
        })
    }

    /// Run selected mechanical checks on the existing projection, independent of Graph.
    ///
    /// # Errors
    /// Rejects invalid parse evidence, English spelling in another language and cancelled work.
    pub fn grammar(
        &self,
        limit: usize,
        selection: &grammar::Selection,
        parse: Option<&[grammar::ParsedWord<'_>]>,
        cancel: &CancellationToken,
    ) -> Result<(Vec<grammar::GrammarFinding>, bool), &'static str> {
        self.check_grammar(limit, selection, parse, cancel)
    }

    fn check_grammar<T: AsRef<str>>(
        &self,
        limit: usize,
        selection: &grammar::Selection,
        parse: Option<&[grammar::ParsedToken<T>]>,
        cancel: &CancellationToken,
    ) -> Result<(Vec<grammar::GrammarFinding>, bool), &'static str> {
        if !Diagnostic::Agreement.supports(&self.config.language) {
            if selection.spelling {
                return Err("spelling requires English prose");
            }
            if selection.repetition && parse.is_none() {
                return Err("repeated words outside English require a parse");
            }
        }
        grammar::check_tokens(&self.doc, limit, selection, parse, cancel)
    }

    /// Run a revision-tagged, whole-document grammar request without advancing any diagnostics.
    ///
    /// # Errors
    /// Rejects limits outside 1..=65,536 and propagates [`Self::grammar`] errors.
    pub fn selected_grammar(
        &self,
        request: &grammar::GrammarRequest,
        cancel: &CancellationToken,
    ) -> Result<grammar::SelectedGrammar, &'static str> {
        if !(1..=65_536).contains(&request.limit) {
            return Err("invalid grammar finding limit");
        }
        let (findings, limited) =
            self.check_grammar(request.limit, &request.selection, request.parse.as_deref(), cancel)?;
        Ok(grammar::SelectedGrammar {
            revision: self.revision,
            sequence: self.sequence,
            language: self.config.language.clone(),
            findings,
            limited,
        })
    }
}

#[cfg(feature = "harper")]
impl AnalysisEngine {
    /// Analyze one bounded block of masked prose. Marks use UTF-8 bytes relative to the block.
    /// Keep the returned marks while compatible speech evidence is pending.
    ///
    /// # Errors
    /// Rejects invalid ranges, unsupported languages, oversized blocks and cancelled work.
    pub fn writing_marks(
        &self,
        checker: &mut EnglishChecker,
        block: Span,
        pos: bool,
        grammar: bool,
        cancel: &CancellationToken,
    ) -> Result<BlockMarks<'static>, CheckError> {
        block.get(&self.doc.source).ok_or(CheckError::InvalidSpan)?;
        let text = block.get(&self.doc.prose).ok_or(CheckError::InvalidSpan)?;
        checker.check(text, &self.config.language, pos, grammar, cancel).map(BlockMarks::into_owned)
    }

    /// Filter retained marks with the current speech and core diagnostics, without rerunning Harper.
    ///
    /// # Errors
    /// Rejects changed prose, unsupported languages and invalid mark coordinates.
    pub fn visible_grammar<'a>(
        &self,
        block: Span,
        marks: &'a BlockMarks<'_>,
    ) -> Result<Vec<&'a GrammarMark>, CheckError> {
        if !Diagnostic::Agreement.supports(&self.config.language) {
            return Err(CheckError::UnsupportedLanguage);
        }
        if block.get(&self.doc.source).is_none() || block.get(&self.doc.prose) != Some(marks.text.as_ref()) {
            return Err(CheckError::InvalidSpan);
        }
        let mut core = Vec::new();
        self.visit_findings(Some(block), |f| {
            if block.contains(f.span) && !f.span.is_empty() {
                core.push((f.rule, Span::new(f.span.start - block.start, f.span.end - block.start)));
            }
        });
        let speech = self.doc.complete_speech().then(|| self.doc.relative_dialogue(block));
        marks.grammar(speech.as_deref(), core)
    }
}
