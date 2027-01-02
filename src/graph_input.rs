//! Revision-bound inputs for applications that schedule Narrative Graph themselves.
use crate::Span;
use narrative_graph::{
    CharacterMention, DocumentAnalysis, NamesDialogueAnalysis, NarrativeGraphError, ReadGap, VoiceMode,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// The capability requested before dispatch. A lean read cannot establish speaker identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphScope {
    NamesAndDialogue,
    Full,
}

/// Stable host identifiers for the complete, resolved extraction inputs.
/// Include source ownership and block layout in projection, and models, aliases, language
/// and selection in options. Context includes incoming state and all resolved corrections.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphKey {
    pub producer: String,
    pub schema: u32,
    pub format: crate::Format,
    pub language: String,
    pub projection: String,
    pub options: String,
    pub context: String,
    pub segmentation: String,
    pub scope: GraphScope,
}

impl GraphKey {
    /// Producer identity required for evidence supplied to this build.
    pub const PRODUCER: &'static str = "narrative-graph@0.12.4";

    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        if self.producer != Self::PRODUCER || self.schema != 1 {
            return Err("incompatible Narrative Graph product");
        }
        for field in [&self.projection, &self.options, &self.context, &self.segmentation] {
            if field.trim().is_empty() || field.len() > 1024 || field.chars().any(char::is_control) {
                return Err("invalid Graph input identity");
            }
        }
        Ok(())
    }
}

/// Compare-and-install guard within one engine. A correction can change generation without an edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphStamp {
    pub revision: u64,
    pub generation: u64,
}

/// Immutable evidence from a single extraction. Long reads retain their reported gaps.
#[derive(Debug, Clone, PartialEq)]
pub enum GraphInput {
    Full(Arc<DocumentAnalysis>),
    Partial { document: Arc<DocumentAnalysis>, gaps: Vec<ReadGap> },
    NamesAndDialogue(Arc<NamesDialogueAnalysis>),
}

impl From<narrative_graph::LongDocument> for GraphInput {
    fn from(read: narrative_graph::LongDocument) -> Self {
        let document = Arc::new(read.document);
        if read.gaps.is_empty() { Self::Full(document) } else { Self::Partial { document, gaps: read.gaps } }
    }
}

/// Coverage of a requested observation. Complete can include an unresolved speaker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    Pending,
    Complete,
    Partial,
    Unsupported,
    Failed,
}

/// Source intervals where inference cannot establish absence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct EvidenceGap {
    pub span: Span,
    pub reason: &'static str,
}

/// Coverage is independent of the work queue and the number of findings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, schemars::JsonSchema)]
pub struct EvidenceStatus {
    pub names: Coverage,
    pub speech: Coverage,
    pub speakers: Coverage,
    pub gaps: Vec<EvidenceGap>,
}

impl EvidenceStatus {
    pub(crate) fn uniform(status: Coverage) -> Self {
        Self { names: status, speech: status, speakers: status, gaps: Vec::new() }
    }
}

/// One spoken piece. The raw speaker guess never becomes a supported speaker here.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Piece {
    pub span: Span,
    pub turn: Span,
    pub tag: Option<Span>,
    pub speaker: Option<Arc<str>>,
    pub confidence: Option<f32>,
    pub supplied: bool,
}

pub(crate) struct EvidenceChange {
    pub names: bool,
    pub speech: bool,
    pub speakers: bool,
}

pub(crate) fn valid(text: &str, source: &str, [a, b]: [usize; 2]) -> bool {
    a < b && text.get(a..b).is_some() && source.get(a..b).is_some()
}

pub(crate) fn name_mentions(mentions: &[CharacterMention]) -> impl Iterator<Item = Span> {
    mentions.iter().filter(|m| m.kind == narrative_graph::MentionKind::Name).map(|m| Span::new(m.span[0], m.span[1]))
}

pub(crate) fn validate(
    text: &str,
    source: &str,
    mentions: &[CharacterMention],
    check: impl Fn(&str) -> narrative_graph::Result<()>,
) -> Result<(), &'static str> {
    // A byte-length preserving mask can hide a multibyte character.
    let validate = |text| {
        check(text).map_err(|error| match error {
            NarrativeGraphError::InvalidEvidenceSpan(span) if mentions.iter().any(|m| m.span == span) => {
                "invalid Graph mention"
            }
            _ => "invalid Graph evidence range or attribution",
        })
    };
    validate(text)?;
    if !std::ptr::eq(text, source) {
        validate(source)?;
    }
    Ok(())
}

pub(crate) fn project(text: &str, source: &str, graph: &DocumentAnalysis) -> Result<Vec<Piece>, &'static str> {
    validate(text, source, &graph.mentions, |s| graph.validate_turns(s))?;
    let mut pieces = Vec::new();
    for turn in graph.supported_turns() {
        if turn.disputed_voice
            || turn.voice.is_some_and(|v| !matches!(v.mode, VoiceMode::DirectSpeech | VoiceMode::ReadAloud))
        {
            continue;
        }
        let line = turn.line;
        let speaker = turn.speaker.map(Arc::from);
        for &[a, b] in &line.spoken_spans {
            pieces.push(Piece {
                span: Span::new(a, b),
                turn: Span::new(line.span[0], line.span[1]),
                tag: line.tag_span.map(|[start, end]| Span::new(start, end)),
                speaker: speaker.clone(),
                confidence: line.confidence,
                supplied: line.supplied,
            });
        }
    }
    pieces.sort_unstable_by_key(|p| p.span);
    Ok(pieces)
}

pub(crate) fn gaps(text: &str, source: &str, gaps: &[ReadGap]) -> Result<(usize, Vec<EvidenceGap>), &'static str> {
    use narrative_graph::GapKind;
    let covered = ReadGap::validate_partial(text, gaps).map_err(|_| "invalid Graph coverage gaps")?;
    let mut projected = Vec::with_capacity(gaps.len());
    for gap in gaps {
        let [start, end] = gap.span;
        if source.get(start..end).is_none() {
            return Err("invalid Graph gap in source");
        }
        let reason = match gap.reason {
            GapKind::BoundaryContext => "boundary_context",
            GapKind::SplitToken => "split_token",
            GapKind::SectionBudget => "section_budget",
        };
        projected.push(EvidenceGap { span: Span::new(start, end), reason });
    }
    Ok((covered, projected))
}

/// Native Graph wire payloads use scene-relative UTF-8 offsets. A partial read must
/// include the gaps reported by the long reader.
#[cfg(feature = "graph-serde")]
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GraphTransfer {
    Full { document: Box<DocumentAnalysis> },
    Partial { document: Box<DocumentAnalysis>, gaps: Vec<ReadGap> },
    NamesAndDialogue { document: Box<NamesDialogueAnalysis> },
}

#[cfg(feature = "graph-serde")]
impl GraphTransfer {
    /// # Errors
    /// Returns an error for an invalid gap count.
    pub fn into_input(self) -> Result<GraphInput, &'static str> {
        Ok(match self {
            Self::Full { document } => GraphInput::Full(document.into()),
            Self::NamesAndDialogue { document } => GraphInput::NamesAndDialogue(document.into()),
            Self::Partial { document, gaps } => {
                if !(1..=narrative_graph::ReadLimits::MAX_SECTIONS).contains(&gaps.len()) {
                    return Err("invalid Graph gap count");
                }
                GraphInput::Partial { document: document.into(), gaps }
            }
        })
    }
}
