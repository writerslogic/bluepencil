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
    pub sentences: Vec<Sentence>,
    pub section: Option<usize>,
    pub(crate) fingerprint: u64,
    words: usize,
    quotes: text::quotes::Quotes,
    quote_lead: text::quotes::QuoteEffect,
    quote_entry: text::quotes::QuoteState,
    protected_block: bool,
    marks: OnceLock<Box<[Mark]>>,
    pub(crate) lens: OnceLock<Box<crate::analysis::readability::LensParagraph>>,
    pub(crate) editor: OnceLock<text::paragraph::EditorCounts>,
    pub(crate) metrics: OnceLock<ParagraphMetrics>,
    pub(crate) readability: OnceLock<crate::stats::readability::ReadabilityTotals>,
}

impl Paragraph {
    pub(crate) fn unsegmented(span: Span) -> Self {
        Self {
            id: 0,
            span,
            sentences: Vec::new(),
            section: None,
            fingerprint: 0,
            words: 0,
            quotes: Default::default(),
            quote_lead: Default::default(),
            quote_entry: Default::default(),
            protected_block: false,
            marks: OnceLock::new(),
            lens: OnceLock::new(),
            editor: OnceLock::new(),
            metrics: OnceLock::new(),
            readability: OnceLock::new(),
        }
    }

    pub fn word_count(&self) -> usize {
        self.words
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

    pub(crate) fn marks(&self) -> &[Mark] {
        self.marks.get_or_init(|| Mark::all(&self.sentences))
    }

    fn metrics(&self, prose: &str) -> &ParagraphMetrics {
        self.metrics.get_or_init(|| {
            let mut metrics =
                ParagraphMetrics { words: self.word_count(), sentences: self.sentences.len(), ..Default::default() };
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
    stem: OnceLock<Arc<String>>,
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
    pub(crate) moved: bool,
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
    pub source: String,
    /// Same byte length as source, with markup masked so offsets align.
    pub prose: String,
    pub headings: Vec<Heading>,
    pub paragraphs: Vec<Paragraph>,
    pub dialogue: Vec<Span>,
    lens_paragraph_bytes: usize,
    pub(crate) lens_analysis: OnceLock<Box<crate::analysis::readability::LensAnalysis>>,
    pub(crate) blue_analysis: OnceLock<Box<crate::analysis::readability::ReadabilityAnalysis>>,
    pub(crate) editor_counts: OnceLock<text::paragraph::EditorCounts>,
    block_starts: Option<Vec<usize>>,
    lines: LineIndex,
    vocabulary: HashMap<Arc<String>, VocabularyEntry>,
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
    fn read_by_chapter(&mut self) {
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

    /// Parse projected plain text with explicit block starts. Other newlines are hard breaks.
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
        let parsed = parse::parse(&source, format);
        let heading_bytes = parsed.headings.iter().map(|heading| heading.title.capacity()).sum();
        let mut doc = Self {
            name,
            block_starts,
            lens_analysis: OnceLock::new(),
            blue_analysis: OnceLock::new(),
            editor_counts: OnceLock::new(),
            lens_paragraph_bytes: 0,
            format,
            lines: LineIndex::new(&source),
            source,
            prose: String::new(),
            headings: parsed.headings,
            paragraphs: Vec::new(),
            dialogue: parsed.dialogue.unwrap_or_default(),
            vocabulary: HashMap::new(),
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
            Some(starts) => text::paragraph::split_blocks(&parsed.prose, starts),
            None => segment_blocks(&parsed.prose, &parsed.breaks, protected),
        };
        doc.resegment(parsed.prose, paragraphs);
        doc
    }

    /// Validates before mutation; invalid UTF-8 byte boundaries never panic.
    pub fn replace(&mut self, span: Span, replacement: &str) -> Result<DocumentChange, &'static str> {
        self.edit(span, replacement, None)
    }

    pub(crate) fn edit(
        &mut self,
        span: Span,
        replacement: &str,
        starts: Option<&[usize]>,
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
            return Ok(self.replace_region(span, replacement, first, last, true, starts.unwrap_or_default()));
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
                return Ok(self.replace_region(span, replacement, index, index + 1, false, &[]));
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
        let mut change = self.resegment(parsed.prose, paragraphs);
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
        first: usize,
        last: usize,
        expand: bool,
        inserted_starts: &[usize],
    ) -> DocumentChange {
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
        let shift = replacement.len() as isize - span.len() as isize;
        let previous_shape = (shift == 0).then(|| sentence_shape(&previous).collect::<Vec<_>>());
        let quote_lead = (!expand).then(|| previous[0].quote_lead);
        if shift != 0 {
            let first_heading = self.headings.partition_point(|heading| heading.span.start < span.end);
            for heading in &mut self.headings[first_heading..] {
                heading.span.start = heading.span.start.wrapping_add_signed(shift);
                heading.span.end = heading.span.end.wrapping_add_signed(shift);
            }
        }
        self.lines.replace(&self.source, span, replacement);
        self.source.replace_range(span.start..span.end, replacement);
        self.prose.replace_range(span.start..span.end, replacement);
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
        let prose = std::mem::take(&mut self.prose);
        let (mut paragraphs, mut change) = self.reuse_paragraphs(&prose, paragraphs, previous, &old_text, from);
        if let Some(lead) = quote_lead
            && let Some(p) = paragraphs.first_mut()
        {
            p.quote_lead = lead;
        }
        change.same_sentence_shape =
            previous_shape.is_some_and(|shape| shape.into_iter().eq(sentence_shape(&paragraphs)));
        self.prose = prose;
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

    fn resegment(&mut self, prose: String, paragraphs: Vec<Paragraph>) -> DocumentChange {
        let old_prose = std::mem::take(&mut self.prose);
        let old = std::mem::take(&mut self.paragraphs);
        let (paragraphs, mut change) = self.reuse_paragraphs(&prose, paragraphs, old, &old_prose, 0);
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
    ) -> (Vec<Paragraph>, DocumentChange) {
        let mut change = DocumentChange { changed: true, ..Default::default() };
        let mut previous: HashMap<u64, VecDeque<Paragraph>> = HashMap::new();
        let mut spellings: HashMap<&str, usize> = HashMap::new();
        let mut tallies: Vec<Tally> = Vec::new();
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
                change.moved |= shift != 0;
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
                p.sentences = text::sentence::split_with(prose, p.span, |span, index| {
                    let spelling = span.slice(prose);
                    let tally = *spellings.entry(spelling).or_insert_with(|| {
                        let lower = Arc::new(text::normalize::fold(spelling));
                        let entry = self.vocabulary.entry(lower).or_insert_with_key(|lower| {
                            self.vocabulary_bytes += spelling_bytes(lower);
                            VocabularyEntry {
                                lower: lower.clone(),
                                count: 0,
                                inside: 0,
                                capitalized_inside: 0,
                                syllables: OnceLock::new(),
                                stem: OnceLock::new(),
                            }
                        });
                        tallies.push(Tally {
                            lower: entry.lower.clone(),
                            capitalized: capitalized(prose, span.start),
                            count: 0,
                            inside: 0,
                        });
                        tallies.len() - 1
                    });
                    let tally = &mut tallies[tally];
                    tally.count += 1;
                    tally.inside += usize::from(index > 0);
                    tally.lower.clone()
                });
                p.quotes = text::quotes::Quotes::scan(p.span.slice(prose));
                p.words = p.sentences.iter().map(|sentence| sentence.words.len()).sum();
                if !p.sentences.is_empty() {
                    self.token_bytes += token_bytes(p);
                }
                if !p.sentences.is_empty() {
                    change.inserted.push(p.id);
                }
                if !p.sentences.is_empty()
                    && let Some(total) = &mut metrics
                {
                    *total = total.merge(*p.metrics(prose));
                }
                if !p.sentences.is_empty()
                    && let Some(total) = &mut readability
                {
                    let current = *p.readability.get_or_init(|| {
                        crate::stats::readability::ReadabilityTotals::of(p.sentences.iter(), prose, |word| {
                            self.syllables(word)
                        })
                    });
                    *total = total.merge(current);
                }
            }
            p.section = self.headings.partition_point(|h| h.span.start < p.span.start).checked_sub(1);
        }
        for tally in tallies {
            let entry = self.vocabulary.get_mut(&tally.lower).expect("added with its first spelling");
            entry.count += tally.count;
            entry.inside += tally.inside;
            entry.capitalized_inside += if tally.capitalized { tally.inside } else { 0 };
            self.total_words += tally.count;
            change.retokenized_words += tally.count;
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
            for (index, w) in p.sentences.iter().flat_map(|s| s.words.iter().enumerate()) {
                let entry = self.vocabulary.get_mut(&w.lower).unwrap();
                entry.count -= 1;
                if index > 0 {
                    entry.inside -= 1;
                    entry.capitalized_inside -= usize::from(capitalized(old_prose, w.span.start - old_origin));
                }
                self.total_words -= 1;
                if entry.count == 0 {
                    self.vocabulary_bytes -= spelling_bytes(&entry.lower);
                    self.vocabulary.remove(&w.lower);
                }
            }
        }
        let mut lead = text::quotes::QuoteEffect::default();
        paragraphs.retain_mut(|p| {
            if p.sentences.is_empty() {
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

    pub fn frequencies(&self) -> impl Iterator<Item = (&str, usize)> {
        self.vocabulary.iter().map(|(word, entry)| (word.as_str(), entry.count))
    }

    pub(crate) fn paragraph_index(&self, id: u64) -> usize {
        self.paragraph_indices[&id]
    }

    pub fn syllables(&self, word: &Word) -> usize {
        self.vocabulary.get(&word.lower).map_or_else(
            || text::syllables::count(&word.lower),
            |entry| *entry.syllables.get_or_init(|| text::syllables::count(&entry.lower)),
        )
    }

    pub fn stem<'a>(&'a self, word: &Word) -> &'a str {
        let entry = &self.vocabulary[&word.lower];
        entry.stem.get_or_init(|| Arc::new(text::lemma::stem(&entry.lower))).as_str()
    }

    pub(crate) fn stem_identity(&self, word: &Word) -> Arc<String> {
        let entry = &self.vocabulary[&word.lower];
        entry.stem.get_or_init(|| Arc::new(text::lemma::stem(&entry.lower))).clone()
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
            crate::stats::readability::ReadabilityTotals::of(p.sentences.iter(), &self.prose, |word| {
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
        self.blue_analysis.take();
        self.editor_counts.take();
        self.lens_analysis.take();
        self.lens_paragraph_bytes = 0;
        self.readability.take();
        for entry in self.vocabulary.values_mut() {
            entry.syllables.take();
            entry.stem.take();
        }
        for p in &mut self.paragraphs {
            p.marks.take();
            p.metrics.take();
            p.readability.take();
            p.lens.take();
            p.editor.take();
        }
        self.source.shrink_to_fit();
        self.prose.shrink_to_fit();
        self.paragraphs.shrink_to_fit();
        self.vocabulary.shrink_to_fit();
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
            + self.prose.capacity()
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
            + self.blue_analysis.get().map_or(0, |a| size_of_val(a.as_ref()) + a.retained_bytes())
            + self.lens_analysis.get().map_or(self.lens_paragraph_bytes, |a| {
                a.retained_bytes() + if a.paragraph_bytes().is_some() { 0 } else { self.lens_paragraph_bytes }
            })
            + self.token_bytes
            + self.paragraph_indices.capacity() * (std::mem::size_of::<(u64, usize)>() + 1)
            + self.vocabulary.capacity()
                * (std::mem::size_of::<Arc<String>>() + std::mem::size_of::<VocabularyEntry>() + 1)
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
        names.retain(|name| {
            !matches!(name.split(['\'', '’']).next(), Some("i"))
                && self.vocabulary.get(name).is_none_or(|e| e.inside == 0 || 2 * e.capitalized_inside > e.inside)
        });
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
                graph_input::validate(&self.prose, &self.source, &read.mentions, &read.dialogue)?;
                self.mentioned_names(name_mentions(&read.mentions), &mut names);
                dialogue.extend(read.dialogue.spoken_passages().map(|([a, b], _)| Span::new(a, b)));
                status.speakers = Coverage::Pending;
                None
            }
            full => {
                let mut covered = self.prose.len();
                let graph = match full {
                    GraphInput::Full(graph) => graph,
                    GraphInput::Partial { document, gaps } => {
                        status = EvidenceStatus::uniform(Coverage::Partial);
                        status.gaps = graph_input::gaps(&self.prose, &self.source, &gaps)?;
                        if let Some(gap) = gaps.last().filter(|g| g.reason == narrative_graph::GapKind::SectionBudget) {
                            covered = gap.span[0];
                        }
                        document
                    }
                    GraphInput::NamesAndDialogue(_) => unreachable!(),
                };
                pieces = graph_input::project(&self.prose[..covered], &self.source, &graph)?;
                self.mentioned_names(name_mentions(&graph.mentions), &mut names);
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
        for Span { start, end } in mentions {
            let first = self.paragraphs.partition_point(|p| p.span.end <= start);
            for p in self.paragraphs[first..].iter().take_while(|p| p.span.start < end) {
                let first = p.sentences.partition_point(|s| s.span.end <= start);
                for s in p.sentences[first..].iter().take_while(|s| s.span.start < end) {
                    let first = s.words.partition_point(|w| w.span.start < start);
                    for word in s.words[first..].iter().take_while(|w| w.span.end <= end) {
                        if !names.contains(word.lower.as_str()) {
                            names.insert(word.lower.as_str().to_owned());
                        }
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

    pub fn sentences(&self) -> impl Iterator<Item = &Sentence> {
        self.paragraphs.iter().flat_map(|p| &p.sentences)
    }
    pub fn words(&self) -> impl Iterator<Item = &Word> {
        self.sentences().flat_map(|s| &s.words)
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
    let shift = |span: &mut Span| {
        span.start = span.start.wrapping_add_signed(delta);
        span.end = span.end.wrapping_add_signed(delta);
    };
    shift(&mut p.span);
    for s in &mut p.sentences {
        shift(&mut s.span);
        for w in &mut s.words {
            shift(&mut w.span);
        }
    }
}

/// Uses of one spelling in newly read text, counted here so that the vocabulary is searched once
/// for each spelling and not for each word.
struct Tally {
    lower: Arc<String>,
    capitalized: bool,
    count: usize,
    /// Uses that do not begin a sentence.
    inside: usize,
}

fn capitalized(prose: &str, at: usize) -> bool {
    prose[at..].starts_with(char::is_uppercase)
}

fn token_bytes(p: &Paragraph) -> usize {
    p.sentences.capacity() * std::mem::size_of::<Sentence>()
        + p.sentences.iter().map(|s| s.words.capacity() * std::mem::size_of::<Word>()).sum::<usize>()
        + p.quotes.retained_bytes()
        // About a quarter of the words of a story.
        + p.words / 4 * std::mem::size_of::<Mark>()
}

type SentenceShape = (Span, Span, usize, Option<usize>, [Option<Arc<String>>; 3]);

fn sentence_shape(paragraphs: &[Paragraph]) -> impl Iterator<Item = SentenceShape> {
    paragraphs.iter().flat_map(|p| {
        p.sentences.iter().map(|s| {
            (
                p.span,
                s.span,
                s.words.len(),
                p.section,
                std::array::from_fn(|i| s.words.get(i).map(|word| word.lower.clone())),
            )
        })
    })
}

#[cfg(feature = "graph")]
fn name_mentions(mentions: &[narrative_graph::CharacterMention]) -> impl Iterator<Item = Span> {
    let names = mentions.iter().filter(|m| m.kind == narrative_graph::MentionKind::Name);
    names.map(move |m| Span::new(m.span[0], m.span[1]))
}

fn spelling_bytes(lower: &String) -> usize {
    2 * (lower.capacity() + std::mem::size_of::<String>() + 2 * std::mem::size_of::<usize>())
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
