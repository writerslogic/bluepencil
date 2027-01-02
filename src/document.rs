mod storage;
mod tokens;
pub use storage::DocumentText;
pub use tokens::{SentenceRef, WordRef, Words};
pub(crate) use tokens::{Token, Tokens};

use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use foldhash::{HashMap, HashMapExt};
#[cfg(feature = "graph")]
use foldhash::{HashSet, HashSetExt};
use serde::Serialize;

use crate::analysis::drift::Mark;
use crate::location::{LineIndex, Position};
use crate::span::Span;
#[cfg(feature = "graph")]
use crate::{Coverage, EvidenceStatus, GraphInput, graph_input};
use crate::{parse, text};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Format {
    Plain,
    Markdown,
    Fountain,
    Html,
    Latex,
}

impl Format {
    /// The format the Node and browser packages call `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "plain" => Self::Plain,
            "markdown" => Self::Markdown,
            "fountain" => Self::Fountain,
            "html" => Self::Html,
            "latex" => Self::Latex,
            _ => return None,
        })
    }

    pub fn from_path(path: &Path) -> Self {
        match path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase().as_str() {
            "md" | "markdown" | "mdown" | "mkd" | "mdx" => Self::Markdown,
            "fountain" | "spmd" => Self::Fountain,
            "html" | "htm" | "xhtml" => Self::Html,
            "tex" | "latex" | "ltx" => Self::Latex,
            _ => Self::Plain,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Word {
    pub span: Span,
    /// Interned case-folded form with typographic apostrophes normalized.
    pub lower: Arc<String>,
}

#[derive(Debug, Clone)]
pub struct Sentence {
    pub span: Span,
    pub words: Vec<Word>,
}

#[derive(Debug, Clone)]
pub struct Paragraph {
    /// Stable across offset changes and exact paragraph moves within a session.
    pub id: u64,
    pub span: Span,
    pub(crate) tokens: Arc<Tokens>,
    pub(crate) slot: usize,
    pub section: Option<usize>,
    pub(crate) fingerprint: u64,
    quotes: text::quotes::Quotes,
    quote_lead: text::quotes::QuoteEffect,
    quote_entry: text::quotes::QuoteState,
    protected_block: bool,
    marks: OnceLock<Box<[Mark]>>,
    pub(crate) lens: OnceLock<Box<crate::analysis::readability::LensParagraph>>,
    pub(crate) editor_sentences: usize,
    pub(crate) editor: OnceLock<text::paragraph::EditorCounts>,
    pub(crate) metrics: OnceLock<ParagraphMetrics>,
    pub(crate) readability: OnceLock<crate::stats::readability::ReadabilityTotals>,
}

impl Paragraph {
    pub(crate) fn unsegmented(span: Span) -> Self {
        Self {
            id: 0,
            span,
            tokens: Arc::default(),
            slot: 0,
            section: None,
            fingerprint: 0,
            quotes: Default::default(),
            quote_lead: Default::default(),
            quote_entry: Default::default(),
            protected_block: false,
            marks: OnceLock::new(),
            lens: OnceLock::new(),
            editor_sentences: 0,
            editor: OnceLock::new(),
            metrics: OnceLock::new(),
            readability: OnceLock::new(),
        }
    }

    pub(crate) fn quoted_at(&self, offset: usize) -> bool {
        self.protected_block || self.quotes.contains(self.quote_entry, offset - self.span.start)
    }

    fn quote_exit(&self) -> text::quotes::QuoteState {
        if self.protected_block { self.quote_entry } else { self.quotes.exit(self.quote_entry) }
    }

    #[cfg(feature = "graph")]
    pub(crate) fn opens_outside_quotes(&self) -> bool {
        self.quote_entry == Default::default()
    }

    pub(crate) fn marks(&self, doc: &Document) -> &[Mark] {
        self.marks.get_or_init(|| Mark::all(doc.sentences_in(self)))
    }

    fn metrics(&self, prose: &str) -> &ParagraphMetrics {
        self.metrics.get_or_init(|| {
            let mut metrics =
                ParagraphMetrics { words: self.word_count(), sentences: self.sentence_count(), ..Default::default() };
            let prose = self.span.slice(prose);
            metrics.characters = text::characters(prose);
            let mut spaces = text::count(prose, |byte| matches!(byte, b' ' | b'\t'..=b'\r'));
            if !prose.is_ascii() {
                for c in prose.chars().filter(|c| !c.is_ascii()) {
                    metrics.characters -= usize::from(text::normalize::PADS.contains(&c));
                    spaces += usize::from(c.is_whitespace());
                }
            }
            metrics.characters_no_spaces = metrics.characters - spaces;
            metrics
        })
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct ParagraphMetrics {
    pub words: usize,
    pub sentences: usize,
    pub characters: usize,
    pub characters_no_spaces: usize,
}

impl ParagraphMetrics {
    pub fn merge(mut self, other: Self) -> Self {
        self.words += other.words;
        self.sentences += other.sentences;
        self.characters += other.characters;
        self.characters_no_spaces += other.characters_no_spaces;
        self
    }
    fn subtract(&mut self, other: Self) {
        self.words -= other.words;
        self.sentences -= other.sentences;
        self.characters -= other.characters;
        self.characters_no_spaces -= other.characters_no_spaces;
    }
}

#[derive(Debug, Clone)]
struct VocabularyEntry {
    lower: Arc<String>,
    count: usize,
    /// Uses after the first word of a sentence, where a capital suggests a name.
    inside: usize,
    capitalized_inside: usize,
    syllables: OnceLock<usize>,
    stem: OnceLock<String>,
    phrase_key: OnceLock<Range<usize>>,
    mixup: OnceLock<crate::analysis::mixups::Opening>,
    number_class: OnceLock<Option<usize>>,
}

impl VocabularyEntry {
    fn phrase_key(&self) -> &str {
        let range = self.phrase_key.get_or_init(|| crate::lexicon::key_range(&self.lower));
        &self.lower[range.clone()]
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct SuffixShift {
    /// First byte after the replaced range in the previous revision.
    pub from_byte: usize,
    pub shift: isize,
}

impl SuffixShift {
    fn new(span: Span, replacement: &str) -> Option<Self> {
        let shift = replacement.len() as isize - span.len() as isize;
        (shift != 0).then_some(Self { from_byte: span.end, shift })
    }

    pub(crate) fn apply(self, mut span: Span) -> Span {
        if span.start >= self.from_byte {
            span.start = span.start.wrapping_add_signed(self.shift);
        }
        if span.end > self.from_byte {
            span.end = span.end.wrapping_add_signed(self.shift);
        }
        span
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Relocation {
    pub owner: u64,
    pub from: usize,
    pub to: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct DocumentChange {
    pub removed: Vec<u64>,
    pub inserted: Vec<u64>,
    pub reused: usize,
    pub retokenized_words: usize,
    pub rescanned_bytes: usize,
    pub changed: bool,
    #[serde(skip)]
    pub(crate) region: Option<Range<usize>>,
    #[serde(skip)]
    pub(crate) removed_slots: Vec<(u64, usize)>,
    #[serde(skip)]
    pub(crate) released_symbols: Vec<u32>,
    #[serde(skip)]
    pub(crate) relocated: Vec<Relocation>,
    #[serde(skip)]
    pub(crate) suffix_shift: Option<SuffixShift>,
    #[serde(skip)]
    pub(crate) same_sentence_shape: bool,
    #[serde(skip)]
    pub(crate) quote_changed: Vec<u64>,
    #[serde(skip)]
    quote_tail: text::quotes::QuoteEffect,
    #[cfg(feature = "graph")]
    #[serde(skip)]
    pub(crate) retired_graph: Option<Arc<narrative_graph::DocumentAnalysis>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Heading {
    pub level: u8,
    pub title: String,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Document {
    pub name: String,
    pub format: Format,
    pub source: DocumentText,
    /// Same byte length as source, with markup masked so offsets align.
    pub prose: DocumentText,
    pub headings: Vec<Heading>,
    pub paragraphs: Vec<Paragraph>,
    pub dialogue: Vec<Span>,
    lens_paragraph_bytes: usize,
    pub(crate) alphabetic: OnceLock<Box<text::tokenize::AlphabeticRanges>>,
    pub(crate) lens_analysis: OnceLock<Box<crate::analysis::readability::LensAnalysis>>,
    pub(crate) blue_analysis: OnceLock<Box<crate::analysis::readability::ReadabilityAnalysis>>,
    pub(crate) editor_counts: OnceLock<text::paragraph::EditorCounts>,
    block_starts: Option<Vec<usize>>,
    lines: LineIndex,
    vocabulary: HashMap<Arc<String>, u32>,
    entries: Vec<Option<VocabularyEntry>>,
    free_symbols: Vec<u32>,
    pub(crate) slot_count: usize,
    free_slots: Vec<usize>,
    paragraph_indices: HashMap<u64, usize>,
    total_words: usize,
    token_bytes: usize,
    vocabulary_bytes: usize,
    heading_bytes: usize,
    next_paragraph: u64,
    metrics: OnceLock<ParagraphMetrics>,
    readability: OnceLock<crate::stats::readability::ReadabilityTotals>,
    #[cfg(feature = "graph")]
    pub(crate) names: HashSet<String>,
    #[cfg(feature = "graph")]
    pub graph: Option<Arc<narrative_graph::DocumentAnalysis>>,
    /// Why Narrative Graph extraction was refused for the current prose, such as text over its size limit.
    #[cfg(feature = "graph")]
    pub graph_error: Option<String>,
    #[cfg(feature = "graph")]
    pub(crate) pieces: Vec<graph_input::Piece>,
    #[cfg(feature = "graph")]
    coverage: EvidenceStatus,
    /// The characters the author named, given to Narrative Graph when names and dialogue are read here.
    #[cfg(feature = "graph")]
    pub(crate) cast: Arc<crate::Cast>,
    /// The language Narrative Graph reads names and dialogue in.
    #[cfg(feature = "graph")]
    language: String,
}

impl Document {
    pub fn parse(name: impl Into<String>, source: impl Into<String>, format: Format) -> Self {
        #[allow(unused_mut)]
        let mut doc = Self::mechanical(name, source, format);
        #[cfg(feature = "graph")]
        doc.ensure_graph();
        doc
    }

    /// [`Document::parse`], reading names and speakers with the characters the author named.
    #[cfg(feature = "graph")]
    pub fn parse_with_cast(
        name: impl Into<String>,
        source: impl Into<String>,
        format: Format,
        cast: impl Into<Arc<crate::Cast>>,
    ) -> Self {
        Self::parse_in(name, source, format, cast, "en")
    }

    /// [`Document::parse_with_cast`] for prose in `language`, a BCP 47 tag.
    #[cfg(feature = "graph")]
    pub fn parse_in(
        name: impl Into<String>,
        source: impl Into<String>,
        format: Format,
        cast: impl Into<Arc<crate::Cast>>,
        language: &str,
    ) -> Self {
        let mut doc = Self::mechanical_in(name, source, format, cast.into(), language);
        doc.ensure_graph();
        doc
    }

    /// Parses and reads names and dialogue chapter by chapter, exactly as [`crate::AnalysisEngine`]
    /// does. Leaves `graph` and speakers empty; use [`Document::parse`] when those are needed.
    pub fn parse_by_chapter(name: impl Into<String>, source: impl Into<String>, format: Format) -> Self {
        #[allow(unused_mut)]
        let mut doc = Self::mechanical(name, source, format);
        #[cfg(feature = "graph")]
        doc.read_by_chapter();
        doc
    }

    /// [`Document::parse_by_chapter`], reading names with the characters the author named.
    #[cfg(feature = "graph")]
    pub fn parse_by_chapter_with_cast(
        name: impl Into<String>,
        source: impl Into<String>,
        format: Format,
        cast: impl Into<Arc<crate::Cast>>,
    ) -> Self {
        Self::parse_by_chapter_in(name, source, format, cast, "en")
    }

    /// [`Document::parse_by_chapter_with_cast`] for prose in `language`, a BCP 47 tag.
    #[cfg(feature = "graph")]
    pub fn parse_by_chapter_in(
        name: impl Into<String>,
        source: impl Into<String>,
        format: Format,
        cast: impl Into<Arc<crate::Cast>>,
        language: &str,
    ) -> Self {
        let mut doc = Self::mechanical_in(name, source, format, cast.into(), language);
        doc.read_by_chapter();
        doc
    }

    #[cfg(feature = "graph")]
    fn mechanical_in(
        name: impl Into<String>,
        source: impl Into<String>,
        format: Format,
        cast: Arc<crate::Cast>,
        language: &str,
    ) -> Self {
        let mut doc = Self::mechanical(name, source, format);
        doc.cast = cast;
        doc.set_language(language);
        doc
    }

    #[cfg(feature = "graph")]
    pub(crate) fn read_by_chapter(&mut self) {
        if self.coverage.speech == Coverage::Unsupported {
            return;
        }
        let mut reader = crate::evidence::ChapterReader::default();
        while let crate::evidence::Progress::Extracted(_) = reader.advance(self, usize::MAX, &Default::default()) {}
    }

    #[cfg(feature = "graph")]
    pub fn with_graph(
        name: impl Into<String>,
        source: impl Into<String>,
        format: Format,
        evidence: Arc<narrative_graph::DocumentAnalysis>,
    ) -> Self {
        let mut doc = Self::mechanical(name, source, format);
        doc.set_graph(evidence).expect("Narrative Graph evidence must reference this document's prose bytes");
        doc
    }

    /// Parse mechanical structure without invoking upstream extraction.
    pub fn mechanical(name: impl Into<String>, source: impl Into<String>, format: Format) -> Self {
        let source = source.into();
        Self::from_source(name.into(), source, format, None)
    }

    /// Parse projected plain text with editor sentence boundaries and explicit block starts.
    /// Other newlines are hard breaks.
    /// Removing a separator joins its blocks. New line feeds within edits are hard breaks.
    ///
    /// # Errors
    /// A block start must immediately follow a line feed and occur in strictly increasing order.
    pub fn with_blocks(name: impl Into<String>, source: String, starts: Vec<usize>) -> Result<Self, &'static str> {
        text::paragraph::validate_editor_starts(&source, &starts)?;
        Ok(Self::from_source(name.into(), source, Format::Plain, Some(starts)))
    }

    /// Byte starts after explicit editor separators, if supplied.
    pub fn editor_breaks(&self) -> Option<&[usize]> {
        self.block_starts.as_deref()
    }

    pub(crate) fn excerpt(&self, range: Span) -> Result<Self, &'static str> {
        range.get(&self.source).ok_or("invalid source range")?;
        let text = range.get(&self.prose).ok_or("invalid prose range")?.to_owned();
        let mut excerpt = if let Some(starts) = &self.block_starts {
            let first = starts.partition_point(|&s| s <= range.start);
            let end = starts.partition_point(|&s| s <= range.end);
            let starts = starts[first..end].iter().map(|s| s - range.start).collect();
            Self::with_blocks("<selection>", text, starts)?
        } else {
            Self::mechanical("<selection>", text, Format::Plain)
        };
        excerpt.format = self.format;
        excerpt.dialogue = self.relative_dialogue(range);
        Ok(excerpt)
    }

    fn from_source(name: String, source: String, format: Format, block_starts: Option<Vec<usize>>) -> Self {
        let source = DocumentText::from(source);
        let parsed = if format == Format::Plain { parse::Parsed::default() } else { parse::parse(&source, format) };
        let prose = if format == Format::Plain { source.clone() } else { parsed.prose.into() };
        let heading_bytes = parsed.headings.iter().map(|heading| heading.title.capacity()).sum();
        let mut doc = Self {
            name,
            block_starts,
            alphabetic: OnceLock::new(),
            lens_analysis: OnceLock::new(),
            blue_analysis: OnceLock::new(),
            editor_counts: OnceLock::new(),
            lens_paragraph_bytes: 0,
            format,
            lines: LineIndex::new(&source),
            source,
            prose: DocumentText::default(),
            headings: parsed.headings,
            paragraphs: Vec::new(),
            dialogue: parsed.dialogue.unwrap_or_default(),
            vocabulary: HashMap::new(),
            entries: Vec::new(),
            free_symbols: Vec::new(),
            slot_count: 0,
            free_slots: Vec::new(),
            paragraph_indices: HashMap::new(),
            total_words: 0,
            token_bytes: 0,
            vocabulary_bytes: 0,
            heading_bytes,
            next_paragraph: 1,
            metrics: OnceLock::new(),
            readability: OnceLock::new(),
            #[cfg(feature = "graph")]
            graph: None,
            #[cfg(feature = "graph")]
            graph_error: None,
            #[cfg(feature = "graph")]
            pieces: Vec::new(),
            #[cfg(feature = "graph")]
            coverage: EvidenceStatus::uniform(Coverage::Pending),
            #[cfg(feature = "graph")]
            names: Default::default(),
            #[cfg(feature = "graph")]
            cast: Default::default(),
            #[cfg(feature = "graph")]
            language: "en".to_owned(),
        };
        let protected = if format == Format::Fountain { &doc.dialogue } else { &parsed.block_quotes };
        let paragraphs = match doc.editor_breaks() {
            Some(starts) => text::paragraph::split_blocks(&prose, starts),
            None => segment_blocks(&prose, &parsed.breaks, protected),
        };
        doc.resegment(prose, paragraphs, None);
        doc
    }

    /// Validates before mutation; invalid UTF-8 byte boundaries never panic.
    pub fn replace(&mut self, span: Span, replacement: &str) -> Result<DocumentChange, &'static str> {
        self.edit(span, replacement, None, false)
    }

    pub(crate) fn edit(
        &mut self,
        span: Span,
        replacement: &str,
        starts: Option<&[usize]>,
        track_runs: bool,
    ) -> Result<DocumentChange, &'static str> {
        if span.start > span.end
            || span.end > self.source.len()
            || !self.source.is_char_boundary(span.start)
            || !self.source.is_char_boundary(span.end)
        {
            return Err("edit must reference UTF-8 boundaries in the current revision");
        }
        let mut changes_blocks = false;
        if let Some(starts) = starts {
            let current = self.editor_breaks().ok_or("block edits require a document with editor blocks")?;
            text::paragraph::validate_editor_starts(replacement, starts)?;
            let first = current.partition_point(|&at| at <= span.start);
            let last = current.partition_point(|&at| at <= span.end);
            changes_blocks = current[first..last].iter().map(|at| at - span.start).ne(starts.iter().copied());
        }
        if !changes_blocks && self.source[span.start..span.end] == *replacement {
            return Ok(DocumentChange::default());
        }
        if self.format == Format::Plain {
            let first = self.paragraphs.partition_point(|p| p.span.end < span.start).saturating_sub(1);
            let last = (self.paragraphs.partition_point(|p| p.span.start <= span.end) + 1).min(self.paragraphs.len());
            return Ok(self.replace_region(span, replacement, first..last, starts.unwrap_or_default(), track_runs));
        }
        if matches!(self.format, Format::Markdown | Format::Fountain) {
            let index = self.paragraphs.partition_point(|p| p.span.end < span.end);
            if let Some(p) = self.paragraphs.get(index)
                && p.span.contains(span)
                && p.span.slice(&self.source) == p.span.slice(&self.prose)
                && markdown_literal(p.span.slice(&self.source))
                && markdown_literal(replacement)
                && markdown_interior(&self.source[p.span.start..span.start])
                && (self.format == Format::Markdown
                    || span.end < p.span.end && stable_fountain_line(&self.source[p.span.start..span.start]))
            {
                return Ok(self.replace_region(span, replacement, index..index + 1, &[], track_runs));
            }
        }
        self.lines.replace(&self.source, span, replacement);
        self.source.replace_range(span.start..span.end, replacement);
        // Fences, comments and Fountain cues carry nonlocal state, so the mask is reparsed in full.
        let parsed = parse::parse(&self.source, self.format);
        self.headings = parsed.headings;
        self.heading_bytes = self.headings.iter().map(|heading| heading.title.capacity()).sum();
        let dialogue = parsed.dialogue.unwrap_or_default();
        let protected = if self.format == Format::Fountain { &dialogue } else { &parsed.block_quotes };
        let paragraphs = segment_blocks(&parsed.prose, &parsed.breaks, protected);
        #[cfg(feature = "graph")]
        let retired_graph =
            if self.prose != parsed.prose || (self.format == Format::Fountain && self.dialogue != dialogue) {
                self.retire_graph()
            } else {
                None
            };
        #[cfg(feature = "graph")]
        if !self.has_evidence() {
            self.dialogue = dialogue;
        }
        #[cfg(not(feature = "graph"))]
        {
            self.dialogue = dialogue;
        }
        #[allow(unused_mut)]
        let mut change = self.resegment(parsed.prose.into(), paragraphs, SuffixShift::new(span, replacement));
        #[cfg(feature = "graph")]
        {
            change.retired_graph = retired_graph;
        }
        Ok(change)
    }

    fn replace_region(
        &mut self,
        span: Span,
        replacement: &str,
        region: Range<usize>,
        inserted_starts: &[usize],
        track_runs: bool,
    ) -> DocumentChange {
        let (first, last) = (region.start, region.end);
        let expand = self.format == Format::Plain;
        let from = if expand {
            if first == 0 { 0 } else { self.paragraphs[first - 1].span.end }
        } else {
            self.paragraphs[first].span.start
        };
        let to = if expand {
            self.paragraphs.get(last).map_or(self.prose.len(), |p| p.span.start)
        } else {
            self.paragraphs[last - 1].span.end
        };
        let old_text = self.prose[from..to].to_owned();
        let previous: Vec<_> = self.paragraphs[first..last]
            .iter_mut()
            .map(|p| {
                let empty = Paragraph::unsegmented(p.span);
                std::mem::replace(p, empty)
            })
            .collect();
        let suffix = SuffixShift::new(span, replacement);
        let shift = suffix.map_or(0, |s| s.shift);
        let previous_shape = track_runs.then(|| sentence_shape(self, &previous, suffix).collect::<Vec<_>>());
        let quote_lead = (!expand).then(|| previous[0].quote_lead);
        if shift != 0 {
            let first_heading = self.headings.partition_point(|heading| heading.span.start < span.end);
            for heading in &mut self.headings[first_heading..] {
                heading.span.start = heading.span.start.wrapping_add_signed(shift);
                heading.span.end = heading.span.end.wrapping_add_signed(shift);
            }
        }
        self.lines.replace(&self.source, span, replacement);
        if self.format == Format::Plain {
            self.prose = DocumentText::default();
            self.source.replace_range(span.range(), replacement);
            self.prose = self.source.clone();
        } else {
            self.source.replace_range(span.range(), replacement);
            self.prose.replace_range(span.range(), replacement);
        }
        let end = to.wrapping_add_signed(shift);
        let mut breaks = Vec::new();
        if let Some(starts) = &mut self.block_starts {
            let first = starts.partition_point(|&at| at <= span.start);
            let last = starts.partition_point(|&at| at <= span.end);
            for at in &mut starts[last..] {
                *at = at.wrapping_add_signed(shift);
            }
            starts.splice(first..last, inserted_starts.iter().map(|s| span.start + s));
            let a = starts.partition_point(|&at| at <= from);
            let b = starts.partition_point(|&at| at < end);
            breaks.extend(starts[a..b].iter().map(|&at| at - from));
        }
        let mut paragraphs = if self.block_starts.is_some() {
            text::paragraph::split_blocks(&self.prose[from..end], &breaks)
        } else {
            text::paragraph::split(&self.prose[from..end], &breaks)
        };
        for p in &mut paragraphs {
            p.span.start += from;
            p.span.end += from;
            p.protected_block = !expand && previous[0].protected_block;
        }
        let prose = self.prose.clone();
        let (mut paragraphs, mut change) = self.reuse_paragraphs(&prose, paragraphs, previous, &old_text, from, suffix);
        if let Some(lead) = quote_lead
            && let Some(p) = paragraphs.first_mut()
        {
            p.quote_lead = lead;
        }
        change.same_sentence_shape =
            previous_shape.is_some_and(|shape| shape.into_iter().eq(sentence_shape(self, &paragraphs, None)));
        if shift != 0 {
            for p in &mut self.paragraphs[last..] {
                shift_paragraph(p, shift);
            }
        }
        let new_end = first + paragraphs.len();
        change.region = Some(first..new_end);
        change.rescanned_bytes = end - from;
        self.paragraphs.splice(first..last, paragraphs);
        if expand && let Some(next) = self.paragraphs.get_mut(new_end) {
            next.quote_lead = change.quote_tail;
        }
        self.update_quote_entries(first, new_end, &mut change);
        for id in &change.removed {
            self.paragraph_indices.remove(id);
        }
        let indexed_end = if new_end == last { new_end } else { self.paragraphs.len() };
        for (index, p) in self.paragraphs[first..indexed_end].iter().enumerate() {
            self.paragraph_indices.insert(p.id, first + index);
        }
        if self.format == Format::Fountain {
            let first = self.dialogue.partition_point(|d| d.end < span.start);
            for spoken in &mut self.dialogue[first..] {
                if spoken.start > span.start {
                    spoken.start = spoken.start.wrapping_add_signed(shift);
                }
                spoken.end = spoken.end.wrapping_add_signed(shift);
            }
        } else {
            self.dialogue.clear();
        }
        #[cfg(feature = "graph")]
        {
            change.retired_graph = self.retire_graph();
        }
        change
    }

    fn resegment(
        &mut self,
        prose: DocumentText,
        paragraphs: Vec<Paragraph>,
        suffix: Option<SuffixShift>,
    ) -> DocumentChange {
        let old_prose = std::mem::take(&mut self.prose);
        let old = std::mem::take(&mut self.paragraphs);
        let (paragraphs, mut change) = self.reuse_paragraphs(&prose, paragraphs, old, &old_prose, 0, suffix);
        self.paragraphs = paragraphs;
        self.update_quote_entries(0, self.paragraphs.len(), &mut change);
        self.paragraph_indices.clear();
        self.paragraph_indices.extend(self.paragraphs.iter().enumerate().map(|(index, p)| (p.id, index)));
        self.prose = prose;
        change.rescanned_bytes = self.prose.len();
        change
    }

    fn update_quote_entries(&mut self, start: usize, end: usize, change: &mut DocumentChange) {
        let mut exit = start.checked_sub(1).map_or_else(Default::default, |i| self.paragraphs[i].quote_exit());
        let first_inserted = change.inserted.first().copied().unwrap_or(u64::MAX);
        for (index, p) in self.paragraphs.iter_mut().enumerate().skip(start) {
            let entry = p.quote_lead.apply(exit);
            if p.quote_entry == entry {
                if index >= end {
                    break;
                }
            } else {
                if p.id < first_inserted && !p.protected_block {
                    change.quote_changed.push(p.id);
                }
                p.quote_entry = entry;
            }
            exit = p.quote_exit();
        }
        change.quote_changed.sort_unstable();
        change.quote_changed.dedup();
    }

    fn reuse_paragraphs(
        &mut self,
        prose: &str,
        mut paragraphs: Vec<Paragraph>,
        old: Vec<Paragraph>,
        old_prose: &str,
        old_origin: usize,
        suffix_shift: Option<SuffixShift>,
    ) -> (Vec<Paragraph>, DocumentChange) {
        let mut change = DocumentChange { changed: true, suffix_shift, ..Default::default() };
        let mut previous: HashMap<u64, VecDeque<Paragraph>> = HashMap::new();
        let mut spellings: HashMap<&str, u32> = HashMap::new();
        let mut spans = Vec::new();
        let editor = self.block_starts.is_some();
        self.alphabetic.take();
        self.blue_analysis.take();
        self.editor_counts.take();
        if let Some(bytes) = self.lens_analysis.take().and_then(|a| a.paragraph_bytes()) {
            self.lens_paragraph_bytes = bytes;
        }
        let mut metrics = self.metrics.take();
        let mut readability = self.readability.take();
        for p in old {
            previous.entry(p.fingerprint).or_default().push_back(p);
        }
        for p in &mut paragraphs {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            p.span.slice(prose).hash(&mut hasher);
            p.fingerprint = hasher.finish();
            let old = previous.get_mut(&p.fingerprint).and_then(|candidates| {
                let i = candidates.iter().position(|old| {
                    Span::new(old.span.start - old_origin, old.span.end - old_origin).slice(old_prose)
                        == p.span.slice(prose)
                })?;
                candidates.remove(i)
            });
            if let Some(mut old) = old {
                let shift = p.span.start as isize - old.span.start as isize;
                if suffix_shift.map_or(old.span, |s| s.apply(old.span)) != p.span {
                    change.relocated.push(Relocation { owner: old.id, from: old.span.start, to: p.span.start });
                }
                shift_paragraph(&mut old, shift);
                if old.protected_block != p.protected_block {
                    change.quote_changed.push(old.id);
                    old.protected_block = p.protected_block;
                }
                *p = old;
                change.reused += 1;
            } else {
                p.id = self.next_paragraph;
                self.next_paragraph += 1;
                p.slot = self.free_slots.pop().unwrap_or_else(|| {
                    let slot = self.slot_count;
                    self.slot_count += 1;
                    slot
                });
                let tokens = Arc::get_mut(&mut p.tokens).expect("new paragraph has no readers");
                let base = p.span.start;
                p.editor_sentences = text::sentence::for_each(
                    prose,
                    p.span,
                    editor,
                    |sentence, words| {
                        for (index, &span) in words.iter().enumerate() {
                            let spelling = span.slice(prose);
                            let sym = *spellings.entry(spelling).or_insert_with(|| self.intern(spelling));
                            let entry = self.entries[sym as usize].as_mut().expect("newly interned spelling");
                            entry.count += 1;
                            if index > 0 {
                                entry.inside += 1;
                                entry.capitalized_inside += usize::from(capitalized(prose, span.start));
                            }
                            tokens.push(Span::new(span.start - base, span.end - base), sym);
                        }
                        tokens.finish_sentence(Span::new(sentence.start - base, sentence.end - base));
                    },
                    &mut spans,
                );
                p.quotes = text::quotes::Quotes::scan(p.span.slice(prose));
                if p.word_count() == 0 {
                    self.free_slots.push(p.slot);
                    continue;
                }
                self.total_words += p.word_count();
                change.retokenized_words += p.word_count();
                self.token_bytes += token_bytes(p);
                change.inserted.push(p.id);
                if let Some(total) = &mut metrics {
                    *total = total.merge(*p.metrics(prose));
                }
                if let Some(total) = &mut readability {
                    let current = *p.readability.get_or_init(|| {
                        crate::stats::readability::ReadabilityTotals::of(self.sentences_in(p), prose, |word| {
                            self.syllables(word)
                        })
                    });
                    *total = total.merge(current);
                }
            }
            p.section = self.headings.partition_point(|h| h.span.start < p.span.start).checked_sub(1);
        }
        for p in previous.into_values().flatten() {
            self.token_bytes -= token_bytes(&p);
            self.lens_paragraph_bytes -= p.lens.get().map_or(0, |cache| cache.retained_bytes());
            if let Some(total) = &mut metrics {
                total.subtract(*p.metrics.get().expect("aggregate metrics cache all paragraphs"));
            }
            if let Some(total) = &mut readability {
                total.subtract(*p.readability.get().expect("aggregate readability caches all paragraphs"));
            }
            change.removed.push(p.id);
            self.free_slots.push(p.slot);
            change.removed_slots.push((p.id, p.slot));
            self.total_words -= p.word_count();
            for sentence in &p.tokens.sentences {
                for i in sentence.first..sentence.end {
                    let sym = p.tokens.words[i as usize].sym;
                    let slot = &mut self.entries[sym as usize];
                    let entry = slot.as_mut().expect("active symbol");
                    entry.count -= 1;
                    if i != sentence.first {
                        entry.inside -= 1;
                        let start = p.span.start - old_origin + p.tokens.span(i as usize).start;
                        entry.capitalized_inside -= usize::from(capitalized(old_prose, start));
                    }
                    if entry.count == 0 {
                        self.vocabulary_bytes -= spelling_bytes(&entry.lower);
                        self.vocabulary.remove(&entry.lower);
                        *slot = None;
                        self.free_symbols.push(sym);
                        change.released_symbols.push(sym);
                    }
                }
            }
        }
        let mut lead = text::quotes::QuoteEffect::default();
        paragraphs.retain_mut(|p| {
            if p.word_count() == 0 {
                if !p.protected_block {
                    lead = lead.then(p.quotes.effect());
                }
                false
            } else {
                p.quote_lead = std::mem::take(&mut lead);
                true
            }
        });
        change.quote_tail = lead;
        change.removed.sort_unstable();
        if let Some(metrics) = metrics {
            let _ = self.metrics.set(metrics);
        }
        if let Some(readability) = readability {
            let _ = self.readability.set(readability);
        }
        (paragraphs, change)
    }

    fn intern(&mut self, spelling: &str) -> u32 {
        let lower = text::normalize::fold(spelling);
        if let Some(&sym) = self.vocabulary.get(&lower) {
            return sym;
        }
        let sym = self.free_symbols.pop().unwrap_or_else(|| {
            let sym = u32::try_from(self.entries.len()).expect("document has too many distinct words");
            self.entries.push(None);
            sym
        });
        self.vocabulary_bytes += spelling_bytes(&lower);
        let lower = Arc::new(lower);
        self.vocabulary.insert(lower.clone(), sym);
        self.entries[sym as usize] = Some(VocabularyEntry {
            lower,
            count: 0,
            inside: 0,
            capitalized_inside: 0,
            syllables: OnceLock::new(),
            stem: OnceLock::new(),
            phrase_key: OnceLock::new(),
            mixup: OnceLock::new(),
            number_class: OnceLock::new(),
        });
        sym
    }

    pub(crate) fn unique_word_count(&self) -> usize {
        self.vocabulary.len()
    }

    pub fn frequencies(&self) -> impl Iterator<Item = (&str, usize)> {
        self.entries.iter().flatten().map(|entry| (entry.lower.as_str(), entry.count))
    }

    pub(crate) fn paragraph_index(&self, id: u64) -> usize {
        self.paragraph_indices[&id]
    }

    fn entry(&self, sym: u32) -> &VocabularyEntry {
        self.entries[sym as usize].as_ref().expect("active document symbol")
    }

    pub(crate) fn lower(&self, sym: u32) -> &str {
        &self.entry(sym).lower
    }

    pub(crate) fn mixup_start(&self, sym: u32) -> crate::analysis::mixups::Opening {
        let entry = self.entry(sym);
        *entry.mixup.get_or_init(|| crate::analysis::mixups::Opening::classify(&entry.lower, entry.phrase_key()))
    }

    pub(crate) fn number_class(&self, sym: u32) -> Option<usize> {
        let entry = self.entry(sym);
        *entry.number_class.get_or_init(|| crate::analysis::numerals::number_class(&entry.lower))
    }

    pub fn syllables(&self, word: WordRef<'_>) -> usize {
        let entry = self.entry(word.sym);
        *entry.syllables.get_or_init(|| text::syllables::count(&entry.lower))
    }

    pub fn stem(&self, word: WordRef<'_>) -> &str {
        let entry = self.entry(word.sym);
        entry.stem.get_or_init(|| text::lemma::stem(&entry.lower))
    }

    pub fn paragraph_metrics<'a>(&self, p: &'a Paragraph) -> &'a ParagraphMetrics {
        p.metrics(&self.prose)
    }

    pub fn metrics(&self) -> &ParagraphMetrics {
        self.metrics.get_or_init(|| {
            self.paragraphs.iter().fold(ParagraphMetrics::default(), |total, p| total.merge(*self.paragraph_metrics(p)))
        })
    }

    pub fn paragraph_readability(&self, p: &Paragraph) -> crate::stats::readability::ReadabilityTotals {
        *p.readability.get_or_init(|| {
            crate::stats::readability::ReadabilityTotals::of(self.sentences_in(p), &self.prose, |word| {
                self.syllables(word)
            })
        })
    }

    pub fn readability_totals(&self) -> crate::stats::readability::ReadabilityTotals {
        *self.readability.get_or_init(|| {
            self.paragraphs.iter().fold(crate::stats::readability::ReadabilityTotals::default(), |total, p| {
                total.merge(self.paragraph_readability(p))
            })
        })
    }

    /// Cache and iterate the alphabetic word ranges used by Lens readability and grammar.
    pub fn alphabetic_words(&self) -> impl ExactSizeIterator<Item = Span> + '_ {
        self.alphabetic
            .get_or_init(|| Box::new(text::tokenize::AlphabeticRanges::new(&self.prose, self.word_count())))
            .iter()
    }

    pub(crate) fn stream_alphabetic_words(&self) -> impl Iterator<Item = Span> + '_ {
        let cached = self.alphabetic.get();
        let source = if cached.is_some() { "" } else { &self.prose };
        cached.into_iter().flat_map(|spans| spans.iter()).chain(text::tokenize::alphabetic_words(source))
    }

    pub fn section_metrics(&self) -> Vec<(Option<usize>, ParagraphMetrics)> {
        self.sections()
            .map(|(section, paragraphs)| {
                let metrics = paragraphs.iter().map(|p| *self.paragraph_metrics(p));
                (section, metrics.fold(ParagraphMetrics::default(), ParagraphMetrics::merge))
            })
            .collect()
    }

    /// Runs of paragraphs under one heading, with the heading's index.
    pub(crate) fn sections(&self) -> impl Iterator<Item = (Option<usize>, &[Paragraph])> {
        self.paragraphs.chunk_by(|a, b| a.section == b.section).map(|run| (run[0].section, run))
    }

    pub fn clear_caches(&mut self) {
        self.metrics.take();
        self.alphabetic.take();
        self.blue_analysis.take();
        self.editor_counts.take();
        self.lens_analysis.take();
        self.lens_paragraph_bytes = 0;
        self.readability.take();
        for entry in self.entries.iter_mut().flatten() {
            entry.syllables.take();
            entry.stem.take();
            entry.phrase_key.take();
            entry.mixup.take();
            entry.number_class.take();
        }
        for (slot, p) in self.paragraphs.iter_mut().enumerate() {
            p.slot = slot;
            p.marks.take();
            p.metrics.take();
            p.readability.take();
            p.lens.take();
            p.editor.take();
        }
        if self.source.shared_with(&self.prose) {
            self.prose = DocumentText::default();
            self.source.shrink_to_fit();
            self.prose = self.source.clone();
        } else {
            self.source.shrink_to_fit();
            self.prose.shrink_to_fit();
        }
        self.paragraphs.shrink_to_fit();
        self.vocabulary.shrink_to_fit();
        while self.entries.last().is_some_and(Option::is_none) {
            self.entries.pop();
        }
        self.free_symbols.retain(|&i| (i as usize) < self.entries.len());
        self.entries.shrink_to_fit();
        self.slot_count = self.paragraphs.len();
        self.free_slots.clear();
        self.free_slots.shrink_to_fit();
        self.free_symbols.shrink_to_fit();
        self.paragraph_indices.shrink_to_fit();
        self.lines.shrink_to_fit();
    }

    /// Whether this revision has any observations, including a partial read.
    #[cfg(feature = "graph")]
    pub fn has_evidence(&self) -> bool {
        matches!(self.coverage.speech, Coverage::Complete | Coverage::Partial)
    }

    /// Assessed capabilities, including omitted regions of a long read.
    #[cfg(feature = "graph")]
    pub fn evidence_status(&self) -> &EvidenceStatus {
        &self.coverage
    }

    /// Whether all speech boundaries are available, including explicit Fountain dialogue.
    pub fn complete_speech(&self) -> bool {
        #[cfg(feature = "graph")]
        if self.coverage.speech == Coverage::Complete {
            return true;
        }
        self.format == Format::Fountain
    }

    /// Estimated retained Rust buffers, excluding allocator overhead and upstream evidence.
    pub fn retained_bytes(&self) -> usize {
        self.source.capacity()
            + if self.source.shared_with(&self.prose) { 0 } else { self.prose.capacity() }
            + self.lines.retained_bytes()
            + self.paragraphs.capacity() * std::mem::size_of::<Paragraph>()
            + self.headings.capacity() * std::mem::size_of::<Heading>()
            + self.heading_bytes
            + self.dialogue.capacity() * std::mem::size_of::<Span>()
            + self.block_starts.as_ref().map_or(0, |v| v.capacity() * size_of::<usize>())
            + {
                #[cfg(feature = "graph")]
                {
                    self.pieces.capacity() * size_of::<graph_input::Piece>()
                        + self.coverage.gaps.capacity() * size_of::<crate::EvidenceGap>()
                }
                #[cfg(not(feature = "graph"))]
                {
                    0
                }
            }
            + self.alphabetic.get().map_or(0, |a| size_of_val(a.as_ref()) + a.retained_bytes())
            + self.blue_analysis.get().map_or(0, |a| size_of_val(a.as_ref()) + a.retained_bytes())
            + self.lens_analysis.get().map_or(self.lens_paragraph_bytes, |a| {
                a.retained_bytes() + if a.paragraph_bytes().is_some() { 0 } else { self.lens_paragraph_bytes }
            })
            + self.token_bytes
            + self.paragraph_indices.capacity() * (std::mem::size_of::<(u64, usize)>() + 1)
            + self.vocabulary.capacity() * (size_of::<(Arc<String>, u32)>() + 1)
            + self.entries.capacity() * size_of::<Option<VocabularyEntry>>()
            + self.free_symbols.capacity() * size_of::<u32>()
            + self.free_slots.capacity() * size_of::<usize>()
            + self.vocabulary_bytes
    }

    /// Gives the document the characters an author named. Names and dialogue read here with other
    /// characters are forgotten, including externally supplied observations.
    #[cfg(feature = "graph")]
    pub(crate) fn set_cast(&mut self, cast: Arc<crate::Cast>) {
        if *cast == *self.cast {
            return;
        }
        self.retire_graph();
        self.cast = cast;
    }

    /// Reads names and dialogue in `language` from now on. Whether that changes the reader.
    #[cfg(feature = "graph")]
    pub(crate) fn set_language(&mut self, language: &str) -> bool {
        if language == self.language {
            return false;
        }
        self.language = language.to_owned();
        self.retire_graph();
        true
    }

    /// Narrative Graph's options for this document's cast and language.
    #[cfg(feature = "graph")]
    pub(crate) fn graph_options(&self) -> narrative_graph::Options {
        let mut options = self.cast.options();
        options.language = narrative_graph::Language::from_tag(&self.language).expect("graph reader is supported");
        options
    }

    /// Forgets everything read from prose that has since changed.
    #[cfg(feature = "graph")]
    pub(crate) fn retire_graph(&mut self) -> Option<Arc<narrative_graph::DocumentAnalysis>> {
        self.names.clear();
        self.pieces = Vec::new();
        if self.format != Format::Fountain {
            self.dialogue.clear();
        }
        self.coverage = EvidenceStatus::uniform(if narrative_graph::Language::from_tag(&self.language).is_some() {
            Coverage::Pending
        } else {
            Coverage::Unsupported
        });
        self.graph_error = None;
        self.graph.take()
    }

    /// Name mentions can span articles ("The Times") and capitalized sentence openers ("Know Tom?").
    /// Only words usually capitalized inside a sentence, or never seen there, remain names.
    #[cfg(feature = "graph")]
    fn retain_capitalized(&self, names: &mut HashSet<String>) {
        names.retain(|name| self.possible_name(name));
    }

    #[cfg(feature = "graph")]
    pub(crate) fn possible_name(&self, name: &String) -> bool {
        if crate::analysis::echoes::character_pairs(&self.language) && name.chars().all(text::tokenize::is_cjk_letter) {
            return true;
        }
        !matches!(name.split(['\'', '’']).next(), Some("i"))
            && self.vocabulary.get(name).is_none_or(|&sym| {
                let e = self.entry(sym);
                e.inside == 0 || e.capitalized_inside > e.inside / 2
            })
    }

    #[cfg(feature = "graph")]
    pub fn set_graph(&mut self, graph: Arc<narrative_graph::DocumentAnalysis>) -> Result<(), &'static str> {
        self.install_graph(GraphInput::Full(graph)).map(drop)
    }

    #[cfg(feature = "graph")]
    pub(crate) fn install_graph(&mut self, input: GraphInput) -> Result<graph_input::EvidenceChange, &'static str> {
        if self.coverage.speech == Coverage::Unsupported {
            return Err("unsupported Narrative Graph language");
        }
        if self.prose.len() > narrative_graph::error::TEXT_LIMIT && !matches!(input, GraphInput::Partial { .. }) {
            return Err("oversized Graph input requires section coverage");
        }
        let mut status = EvidenceStatus::uniform(Coverage::Complete);
        let mut names = HashSet::new();
        let mut dialogue = Vec::new();
        let mut pieces = Vec::new();
        let graph = match input {
            GraphInput::NamesAndDialogue(read) => {
                graph_input::validate(&self.prose, &self.source, &read.mentions, |s| read.validate_ranges(s))?;
                self.mentioned_names(graph_input::name_mentions(&read.mentions), &mut names);
                dialogue.extend(read.dialogue.spoken_passages().map(|([a, b], _)| Span::new(a, b)));
                status.speakers = Coverage::Pending;
                None
            }
            full => {
                let (covered, graph) = match full {
                    GraphInput::Full(graph) => (self.prose.len(), graph),
                    GraphInput::Partial { document, gaps } => {
                        status = EvidenceStatus::uniform(Coverage::Partial);
                        let (covered, projected) = graph_input::gaps(&self.prose, &self.source, &gaps)?;
                        status.gaps = projected;
                        (covered, document)
                    }
                    GraphInput::NamesAndDialogue(_) => unreachable!(),
                };
                pieces = graph_input::project(&self.prose[..covered], &self.source[..covered], &graph)?;
                self.mentioned_names(graph_input::name_mentions(&graph.mentions), &mut names);
                dialogue.extend(pieces.iter().map(|p| p.span));
                (status.speech == Coverage::Complete).then_some(graph)
            }
        };
        self.retain_capitalized(&mut names);
        let boundaries_changed = self.install_speech(dialogue);
        let change = graph_input::EvidenceChange {
            names: self.names != names || self.coverage.names != status.names,
            speech: boundaries_changed || self.format != Format::Fountain && self.coverage.speech != status.speech,
            speakers: self.pieces != pieces || self.coverage.speakers != status.speakers,
        };
        self.names = names;
        self.graph = graph;
        self.graph_error = None;
        self.pieces = pieces;
        self.coverage = status;
        Ok(change)
    }

    #[cfg(feature = "graph")]
    fn install_speech(&mut self, mut spans: Vec<Span>) -> bool {
        if self.format == Format::Fountain {
            return false;
        }
        spans.sort_unstable();
        spans.dedup_by(|next, last| {
            if last.end > next.start {
                last.end = last.end.max(next.end);
                true
            } else {
                false
            }
        });
        let changed = self.dialogue != spans;
        self.dialogue = spans;
        changed
    }

    /// Takes names and dialogue from graphs that each read the prose from an offset on. Speakers need
    /// the whole document, so none are recorded.
    #[cfg(feature = "graph")]
    pub(crate) fn set_chapters<'a>(
        &mut self,
        chapters: impl IntoIterator<Item = (&'a crate::evidence::Evidence, usize)>,
        gaps: Vec<crate::EvidenceGap>,
    ) {
        let mut names = HashSet::new();
        let mut dialogue = Vec::new();
        let mut any_read = false;
        for (evidence, offset) in chapters {
            any_read = true;
            let absolute = |&[a, b]: &[u32; 2]| Span::new(a as usize + offset, b as usize + offset);
            self.mentioned_names(evidence.names.iter().map(absolute), &mut names);
            dialogue.extend(evidence.spoken.iter().map(absolute));
        }
        self.retain_capitalized(&mut names);
        self.names = names;
        self.install_speech(dialogue);
        self.pieces.clear();
        self.graph = None;
        let state = if gaps.is_empty() {
            Coverage::Complete
        } else if !any_read {
            Coverage::Failed
        } else {
            Coverage::Partial
        };
        self.coverage = EvidenceStatus { names: state, speech: state, speakers: Coverage::Pending, gaps };
    }

    /// Collects the words of every name mentioned in `graph`, which read the prose from `offset` on.
    #[cfg(feature = "graph")]
    fn mentioned_names(&self, mentions: impl Iterator<Item = Span>, names: &mut HashSet<String>) {
        let pairs = crate::analysis::echoes::character_pairs(&self.language);
        for Span { start, end } in mentions {
            if pairs {
                let mut previous = None;
                for (at, c) in self.prose[start..end].char_indices() {
                    if c.is_alphabetic() && text::tokenize::is_cjk_letter(c) {
                        if let Some(first) = previous {
                            let pair = &self.prose[start + first..start + at + c.len_utf8()];
                            if !names.contains(pair) {
                                names.insert(pair.to_owned());
                            }
                        }
                        previous = Some(at);
                    } else {
                        previous = None;
                    }
                }
            }
            let first = self.paragraphs.partition_point(|p| p.span.end <= start);
            for p in self.paragraphs[first..].iter().take_while(|p| p.span.start < end) {
                let words = self.words_in(p);
                let first = words.partition_point(|w| w.span.start < start);
                for word in words.slice(first..).take_while(|w| w.span.end <= end) {
                    if !names.contains(word.lower.as_str()) {
                        names.insert(word.lower.clone());
                    }
                }
            }
        }
    }

    /// Run the standalone reader once, retaining section gaps instead of skipping long paragraphs.
    #[cfg(feature = "graph")]
    pub fn ensure_graph(&mut self) {
        if self.graph.is_some() || self.graph_error.is_some() || self.coverage.speech == Coverage::Unsupported {
            return;
        }
        let read = narrative_graph::analyze_long_document_in(
            &self.prose,
            &self.graph_options(),
            &self.cast.context(),
            &[],
            Default::default(),
        );
        match read {
            Ok(read) => {
                if let Err(error) = self.install_graph(read.into()) {
                    self.fail_graph(error.to_owned());
                } else if !self.coverage.gaps.is_empty() {
                    self.graph_error = Some("partial Narrative Graph coverage".into());
                }
            }
            Err(error) => self.fail_graph(error.to_string()),
        }
    }

    #[cfg(feature = "graph")]
    pub(crate) fn fail_graph(&mut self, error: String) {
        self.retire_graph();
        self.coverage = EvidenceStatus::uniform(Coverage::Failed);
        self.graph_error = Some(error);
    }

    pub fn word_count(&self) -> usize {
        self.total_words
    }
    /// The text to show a reader, at the same offsets as the source: the source itself, or the prose
    /// where tags and commands would bury it.
    pub fn readable(&self) -> &str {
        if matches!(self.format, Format::Html | Format::Latex) { &self.prose } else { &self.source }
    }
    pub fn text(&self, span: Span) -> &str {
        span.slice(&self.source)
    }
    pub fn position(&self, offset: usize) -> Position {
        self.lines.position(&self.source, offset)
    }
    pub fn utf16_position(&self, offset: usize) -> Position {
        self.lines.utf16_position(&self.source, offset)
    }
    pub fn source_index(&self) -> &crate::location::SourceIndex {
        self.lines.source_index()
    }
    pub fn byte_offset(&self, line: usize, utf16_column: usize) -> Option<usize> {
        self.lines.byte_offset(&self.source, line, utf16_column)
    }
    pub(crate) fn dialogue_in(&self, span: Span) -> &[Span] {
        if span.is_empty() {
            return &[];
        }
        let first = self.dialogue.partition_point(|d| d.end <= span.start);
        let remaining = &self.dialogue[first..];
        &remaining[..remaining.partition_point(|d| d.start < span.end)]
    }

    pub(crate) fn relative_dialogue(&self, range: Span) -> Vec<Span> {
        self.dialogue_in(range)
            .iter()
            .map(|d| Span::new(d.start.saturating_sub(range.start), d.end.min(range.end) - range.start))
            .collect()
    }

    /// True when any part of a nonempty range overlaps a spoken piece.
    pub fn overlaps_dialogue(&self, span: Span) -> bool {
        let i = self.dialogue.partition_point(|d| d.end <= span.start);
        !span.is_empty() && self.dialogue.get(i).is_some_and(|d| d.start < span.end)
    }

    pub fn in_dialogue(&self, span: Span) -> bool {
        let i = self.dialogue.partition_point(|d| d.end < span.end);
        self.dialogue.get(i).is_some_and(|d| d.contains(span))
    }
    pub fn section_title(&self, index: Option<usize>) -> &str {
        index.and_then(|i| self.headings.get(i)).map_or("(untitled)", |h| h.title.as_str())
    }
}

fn segment_blocks(prose: &str, breaks: &[usize], protected: &[Span]) -> Vec<Paragraph> {
    let mut paragraphs = text::paragraph::split(prose, breaks);
    if !protected.is_empty() {
        let mut index = 0;
        for p in &mut paragraphs {
            while protected.get(index).is_some_and(|s| s.end <= p.span.start) {
                index += 1;
            }
            p.protected_block = protected.get(index).is_some_and(|s| s.start < p.span.end);
        }
    }
    paragraphs
}

fn shift_paragraph(p: &mut Paragraph, delta: isize) {
    if delta == 0 {
        return;
    }
    p.span = p.span.shifted(delta);
}

fn capitalized(prose: &str, at: usize) -> bool {
    prose[at..].starts_with(char::is_uppercase)
}

fn token_bytes(p: &Paragraph) -> usize {
    p.tokens.retained_bytes()
        + p.quotes.retained_bytes()
        // About a quarter of the words of a story.
        + p.word_count() / 4 * std::mem::size_of::<Mark>()
}

type SentenceShape = (Span, usize, Option<usize>, Option<u32>, bool);

fn sentence_shape<'a>(
    doc: &'a Document,
    paragraphs: &'a [Paragraph],
    suffix: Option<SuffixShift>,
) -> impl Iterator<Item = SentenceShape> + 'a {
    paragraphs.iter().flat_map(move |p| {
        doc.sentences_in(p).enumerate().map(move |(i, s)| {
            (
                suffix.map_or(s.span, |shift| shift.apply(s.span)),
                s.words.len(),
                p.section,
                s.words.first().map(|word| word.sym),
                crate::analysis::echoes::breaks_run(doc, p, i),
            )
        })
    })
}

fn spelling_bytes(lower: &String) -> usize {
    lower.capacity() + size_of::<String>() + 2 * size_of::<usize>()
}

fn markdown_interior(prefix: &str) -> bool {
    let line = prefix.rsplit_once('\n').map_or(prefix, |(_, line)| line).trim_start();
    let first = line.split_whitespace().next().unwrap_or_default();
    first.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && line.as_bytes().get(first.len()).is_some_and(u8::is_ascii_whitespace)
}

fn stable_fountain_line(prefix: &str) -> bool {
    prefix.split_whitespace().next().is_some_and(|word| word.chars().any(char::is_lowercase))
}

fn markdown_literal(text: &str) -> bool {
    !text.bytes().any(|b| {
        matches!(
            b,
            b'\n'
                | b'\r'
                | b'`'
                | b'~'
                | b'!'
                | b'['
                | b']'
                | b'<'
                | b'>'
                | b'\\'
                | b'_'
                | b'*'
                | b'|'
                | b'#'
                | b':'
                | b'-'
                | b'+'
                | b'='
        )
    })
}
