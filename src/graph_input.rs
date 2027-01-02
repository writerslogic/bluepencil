//! Revision-bound inputs for applications that schedule Narrative Graph themselves.
use crate::Span;
use narrative_graph::{CharacterMention, Dialogue, DocumentAnalysis, NamesDialogueAnalysis, ReadGap, VoiceMode};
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
    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        if self.producer != "narrative-graph@0.12.2" || self.schema != 1 {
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
    dialogue: &Dialogue,
) -> Result<(), &'static str> {
    let probability = |chance: f32| (0.0..=1.0).contains(&chance);
    if mentions.iter().any(|m| !valid(text, source, m.span) || m.confidence.is_some_and(|c| !probability(c))) {
        return Err("invalid Graph mention");
    }
    if !dialogue.lines.is_sorted_by_key(|line| line.span) {
        return Err("unordered Graph turns");
    }
    let mut enclosing = Vec::<[usize; 2]>::new();
    for line in &dialogue.lines {
        while enclosing.last().is_some_and(|outer| outer[1] <= line.span[0]) {
            enclosing.pop();
        }
        if let Some(outer) = enclosing.last()
            && (line.span[0] == outer[0] || line.span[1] > outer[1])
        {
            return Err("crossing or duplicate Graph turns");
        }
        enclosing.push(line.span);
        if !valid(text, source, line.span)
            || line.spoken_spans.is_empty()
            || line.tag_span.is_some_and(|tag| !valid(text, source, tag))
            || line.speaker.iter().chain(&line.listener).any(|id| id.trim().is_empty())
            || line.possible_speakers.iter().any(|candidate| candidate.speaker.trim().is_empty())
            || !line
                .confidence
                .into_iter()
                .chain(line.listener_confidence)
                .chain(line.possible_speakers.iter().map(|s| s.confidence))
                .all(probability)
        {
            return Err("invalid Graph turn");
        }
        let mut previous = line.span[0];
        for &[a, b] in &line.spoken_spans {
            if a < previous
                || b > line.span[1]
                || !valid(text, source, [a, b])
                || line.tag_span.is_some_and(|[start, end]| start < b && end > a)
            {
                return Err("invalid Graph speech or tag range");
            }
            previous = b;
        }
    }
    Ok(())
}

pub(crate) fn project(text: &str, source: &str, graph: &DocumentAnalysis) -> Result<Vec<Piece>, &'static str> {
    validate(text, source, &graph.mentions, &graph.dialogue)?;
    if !graph.story.voices.is_sorted_by_key(|v| v.span)
        || graph.story.spans().any(|s| !valid(text, source, s))
        || graph.story.voices.iter().any(|v| {
            v.content.iter().any(|s| s[0] < v.span[0] || s[1] > v.span[1])
                || v.content.windows(2).any(|pair| pair[0][1] > pair[1][0])
                || v.roles.iter().any(|r| {
                    matches!(&r.resolution, narrative_graph::VoiceResolution::Known { characters }
                if characters.is_empty() || characters.iter().any(|id|id.trim().is_empty()))
                })
        })
    {
        return Err("invalid Graph voice or story range");
    }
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

pub(crate) fn gaps(text: &str, source: &str, gaps: &[ReadGap]) -> Result<Vec<EvidenceGap>, &'static str> {
    use narrative_graph::GapKind;
    if gaps.is_empty() || gaps.len() > 256 || !gaps.is_sorted_by_key(|g| g.span) {
        return Err("invalid Graph coverage");
    }
    gaps.iter()
        .enumerate()
        .map(|(i, gap)| {
            if !valid(text, source, gap.span)
                || (gap.reason == GapKind::SectionBudget && (gap.span[1] != text.len() || i + 1 != gaps.len()))
            {
                return Err("invalid Graph gap");
            }
            let reason = match gap.reason {
                GapKind::BoundaryContext => "boundary_context",
                GapKind::SplitToken => "split_token",
                GapKind::SectionBudget => "section_budget",
            };
            Ok(EvidenceGap { span: Span::new(gap.span[0], gap.span[1]), reason })
        })
        .collect()
}

/// Native Graph wire payloads use scene-relative UTF-8 offsets. A partial read must
/// include the gaps reported by the long reader.
#[cfg(feature = "graph-serde")]
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GraphTransfer {
    Full { document: Box<DocumentAnalysis> },
    Partial { document: Box<DocumentAnalysis>, gaps: Vec<TransferGap> },
    NamesAndDialogue { document: Box<NamesDialogueAnalysis> },
}

#[cfg(feature = "graph-serde")]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransferGap {
    span: [usize; 2],
    reason: String,
}

#[cfg(feature = "graph-serde")]
impl GraphTransfer {
    /// # Errors
    /// Returns an error for an unknown gap reason or invalid section count.
    pub fn into_input(self) -> Result<GraphInput, &'static str> {
        use narrative_graph::GapKind;
        Ok(match self {
            Self::Full { document } => GraphInput::Full(document.into()),
            Self::NamesAndDialogue { document } => GraphInput::NamesAndDialogue(document.into()),
            Self::Partial { document, gaps } => {
                if !(1..=256).contains(&gaps.len()) {
                    return Err("invalid Graph gap count");
                }
                let gaps = gaps
                    .into_iter()
                    .map(|gap| {
                        let reason = match gap.reason.as_str() {
                            "boundary_context" => GapKind::BoundaryContext,
                            "split_token" => GapKind::SplitToken,
                            "section_budget" => GapKind::SectionBudget,
                            _ => return Err("unknown Graph gap reason"),
                        };
                        Ok(ReadGap { span: gap.span, reason })
                    })
                    .collect::<Result<_, _>>()?;
                GraphInput::Partial { document: document.into(), gaps }
            }
        })
    }
}
