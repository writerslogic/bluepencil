use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::{Arc, OnceLock};

use serde::Serialize;

use crate::location::{LineIndex, Position};
use crate::span::Span;
use crate::{parse, text};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Plain,
    Markdown,
    Fountain,
}

impl Format {
    pub fn from_path(path: &Path) -> Self {
        match path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase().as_str() {
            "md" | "markdown" | "mdown" | "mkd" | "mdx" => Self::Markdown,
            "fountain" | "spmd" => Self::Fountain,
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
    pub(crate) metrics: OnceLock<ParagraphMetrics>,
    pub(crate) readability: OnceLock<crate::stats::readability::ReadabilityTotals>,
}

impl Paragraph {
    pub fn word_count(&self) -> usize {
        self.metrics.get().map_or_else(|| self.sentences.iter().map(|s| s.words.len()).sum(), |m| m.words)
    }

    fn metrics(&self, prose: &str) -> &ParagraphMetrics {
        self.metrics.get_or_init(|| {
            let mut metrics =
                ParagraphMetrics { words: self.word_count(), sentences: self.sentences.len(), ..Default::default() };
            for c in self.span.slice(prose).chars() {
                metrics.characters += 1;
                metrics.characters_no_spaces += usize::from(!c.is_whitespace());
            }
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
    syllables: OnceLock<usize>,
    stem: OnceLock<Arc<String>>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct DocumentChange {
    pub removed: Vec<u64>,
    pub inserted: Vec<u64>,
    pub reused: usize,
    pub retokenized_words: usize,
    pub changed: bool,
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
    lines: LineIndex,
    vocabulary: HashMap<Arc<String>, VocabularyEntry>,
    total_words: usize,
    next_paragraph: u64,
    metrics: OnceLock<ParagraphMetrics>,
    readability: OnceLock<crate::stats::readability::ReadabilityTotals>,
    #[cfg(feature = "graph")]
    pub(crate) names: std::collections::HashSet<String>,
    #[cfg(feature = "graph")]
    pub graph: Option<Arc<narrative_graph::DocumentAnalysis>>,
}

impl Document {
    pub fn parse(name: impl Into<String>, source: impl Into<String>, format: Format) -> Self {
        #[allow(unused_mut)]
        let mut doc = Self::mechanical(name, source, format);
        #[cfg(feature = "graph")]
        doc.ensure_graph();
        doc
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
        let parsed = parse::parse(&source, format);
        let mut doc = Self {
            name: name.into(),
            format,
            lines: LineIndex::new(&source),
            source,
            prose: String::new(),
            headings: parsed.headings,
            paragraphs: Vec::new(),
            dialogue: parsed.dialogue.unwrap_or_default(),
            vocabulary: HashMap::new(),
            total_words: 0,
            next_paragraph: 1,
            metrics: OnceLock::new(),
            readability: OnceLock::new(),
            #[cfg(feature = "graph")]
            graph: None,
            #[cfg(feature = "graph")]
            names: Default::default(),
        };
        doc.resegment(parsed.prose, &parsed.breaks);
        doc
    }

    /// Validates before mutation; invalid UTF-8 byte boundaries never panic.
    pub fn replace(&mut self, span: Span, replacement: &str) -> Result<DocumentChange, &'static str> {
        if span.start > span.end
            || span.end > self.source.len()
            || !self.source.is_char_boundary(span.start)
            || !self.source.is_char_boundary(span.end)
        {
            return Err("edit must reference UTF-8 boundaries in the current revision");
        }
        if self.source[span.start..span.end] == *replacement {
            return Ok(DocumentChange::default());
        }
        if self.format == Format::Plain {
            let first = self.paragraphs.partition_point(|p| p.span.end < span.start).saturating_sub(1);
            let last = (self.paragraphs.partition_point(|p| p.span.start <= span.end) + 1).min(self.paragraphs.len());
            return Ok(self.replace_region(span, replacement, first, last, true));
        }
        if self.format == Format::Markdown {
            let index = self.paragraphs.partition_point(|p| p.span.end < span.end);
            if let Some(p) = self.paragraphs.get(index)
                && p.span.contains(span)
                && p.span.slice(&self.source) == p.span.slice(&self.prose)
                && markdown_literal(p.span.slice(&self.source))
                && markdown_literal(replacement)
            {
                return Ok(self.replace_region(span, replacement, index, index + 1, false));
            }
        }
        self.lines.replace(&self.source, span, replacement);
        self.source.replace_range(span.start..span.end, replacement);
        // Fences, comments and Fountain cues carry nonlocal state. Reparse the mask,
        // then reuse tokenized paragraphs only after exact byte comparison.
        let parsed = parse::parse(&self.source, self.format);
        self.headings = parsed.headings;
        self.dialogue = parsed.dialogue.unwrap_or_default();
        #[cfg(feature = "graph")]
        {
            self.graph = None;
            self.names.clear();
        }
        Ok(self.resegment(parsed.prose, &parsed.breaks))
    }

    fn replace_region(
        &mut self,
        span: Span,
        replacement: &str,
        first: usize,
        last: usize,
        expand: bool,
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
        let previous: Vec<_> = self.paragraphs.drain(first..last).collect();
        let shift = replacement.len() as isize - span.len() as isize;
        for heading in &mut self.headings {
            if heading.span.start >= span.end {
                heading.span.start = heading.span.start.wrapping_add_signed(shift);
                heading.span.end = heading.span.end.wrapping_add_signed(shift);
            }
        }
        self.lines.replace(&self.source, span, replacement);
        self.source.replace_range(span.start..span.end, replacement);
        self.prose.replace_range(span.start..span.end, replacement);
        let end = to.wrapping_add_signed(shift);
        let mut paragraphs = text::paragraph::split(&self.prose[from..end], &[]);
        for p in &mut paragraphs {
            p.span.start += from;
            p.span.end += from;
        }
        let prose = std::mem::take(&mut self.prose);
        let (paragraphs, change) = self.reuse_paragraphs(&prose, paragraphs, previous, &old_text, from);
        self.prose = prose;
        for p in &mut self.paragraphs[first..] {
            shift_paragraph(p, shift);
        }
        self.paragraphs.splice(first..first, paragraphs);
        self.dialogue.clear();
        #[cfg(feature = "graph")]
        {
            self.graph = None;
            self.names.clear();
        }
        change
    }

    fn resegment(&mut self, prose: String, breaks: &[usize]) -> DocumentChange {
        let old_prose = std::mem::take(&mut self.prose);
        let old = std::mem::take(&mut self.paragraphs);
        let paragraphs = text::paragraph::split(&prose, breaks);
        let (paragraphs, change) = self.reuse_paragraphs(&prose, paragraphs, old, &old_prose, 0);
        self.paragraphs = paragraphs;
        self.prose = prose;
        change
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
        let mut raw_tokens = HashMap::new();
        let mut metrics = self.metrics.take();
        let mut readability = self.readability.take();
        for p in old {
            previous.entry(p.fingerprint).or_default().push_back(p);
        }
        for p in &mut paragraphs {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            p.span.slice(&prose).hash(&mut hasher);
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
                shift_paragraph(&mut old, shift);
                *p = old;
                change.reused += 1;
            } else {
                p.id = self.next_paragraph;
                self.next_paragraph += 1;
                p.sentences = text::sentence::split_cached(prose, p.span, &mut raw_tokens);
                for word in p.sentences.iter_mut().flat_map(|s| &mut s.words) {
                    let entry = self.vocabulary.entry(word.lower.clone()).or_insert_with(|| VocabularyEntry {
                        lower: word.lower.clone(),
                        count: 0,
                        syllables: OnceLock::new(),
                        stem: OnceLock::new(),
                    });
                    word.lower = entry.lower.clone();
                    entry.count += 1;
                    self.total_words += 1;
                    change.retokenized_words += 1;
                }
                change.inserted.push(p.id);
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
        for p in previous.into_values().flatten() {
            if let Some(total) = &mut metrics {
                total.subtract(*p.metrics.get().expect("aggregate metrics cache all paragraphs"));
            }
            if let Some(total) = &mut readability {
                total.subtract(*p.readability.get().expect("aggregate readability caches all paragraphs"));
            }
            change.removed.push(p.id);
            for w in p.sentences.iter().flat_map(|s| &s.words) {
                let entry = self.vocabulary.get_mut(&w.lower).unwrap();
                entry.count -= 1;
                self.total_words -= 1;
                if entry.count == 0 {
                    self.vocabulary.remove(&w.lower);
                }
            }
        }
        paragraphs.retain(|p| !p.sentences.is_empty());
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
        let mut out: Vec<(Option<usize>, ParagraphMetrics)> = Vec::new();
        for p in &self.paragraphs {
            let metrics = *self.paragraph_metrics(p);
            if let Some((section, total)) = out.last_mut()
                && *section == p.section
            {
                *total = total.merge(metrics);
            } else {
                out.push((p.section, metrics));
            }
        }
        out
    }

    pub fn clear_caches(&mut self) {
        self.metrics.take();
        self.readability.take();
        for entry in self.vocabulary.values_mut() {
            entry.syllables.take();
            entry.stem.take();
        }
        for p in &mut self.paragraphs {
            p.metrics.take();
            p.readability.take();
        }
        self.source.shrink_to_fit();
        self.prose.shrink_to_fit();
        self.paragraphs.shrink_to_fit();
        self.vocabulary.shrink_to_fit();
        self.lines.shrink_to_fit();
    }

    /// Estimated retained Rust buffers, excluding allocator overhead and upstream evidence.
    pub fn retained_bytes(&self) -> usize {
        self.source.capacity()
            + self.prose.capacity()
            + self.lines.retained_bytes()
            + self.paragraphs.capacity() * std::mem::size_of::<Paragraph>()
            + self.headings.capacity() * std::mem::size_of::<Heading>()
            + self.headings.iter().map(|h| h.title.capacity()).sum::<usize>()
            + self.dialogue.capacity() * std::mem::size_of::<Span>()
            + self
                .paragraphs
                .iter()
                .map(|p| {
                    p.sentences.capacity() * std::mem::size_of::<Sentence>()
                        + p.sentences.iter().map(|s| s.words.capacity() * std::mem::size_of::<Word>()).sum::<usize>()
                })
                .sum::<usize>()
            + self.vocabulary.capacity()
                * (std::mem::size_of::<Arc<String>>() + std::mem::size_of::<VocabularyEntry>() + 1)
            + self
                .vocabulary
                .iter()
                .map(|(_, v)| {
                    v.lower.capacity()
                        + std::mem::size_of::<String>()
                        + 2 * std::mem::size_of::<usize>()
                        + v.stem.get().map_or(0, |s| {
                            s.capacity() + std::mem::size_of::<String>() + 2 * std::mem::size_of::<usize>()
                        })
                })
                .sum::<usize>()
    }

    #[cfg(feature = "graph")]
    pub fn set_graph(&mut self, graph: Arc<narrative_graph::DocumentAnalysis>) -> Result<(), &'static str> {
        for [start, end] in graph
            .mentions
            .iter()
            .map(|m| m.span)
            .chain(graph.dialogue.lines.iter().flat_map(|line| line.spoken_spans.iter().copied()))
        {
            if start > end
                || end > self.prose.len()
                || !self.prose.is_char_boundary(start)
                || !self.prose.is_char_boundary(end)
            {
                return Err("Narrative Graph evidence must reference the current masked prose bytes");
            }
        }
        let mut names = std::collections::HashSet::new();
        for mention in graph.mentions.iter().filter(|m| m.kind == narrative_graph::MentionKind::Name) {
            let first = self.paragraphs.partition_point(|p| p.span.end <= mention.span[0]);
            for p in self.paragraphs[first..].iter().take_while(|p| p.span.start < mention.span[1]) {
                let first = p.sentences.partition_point(|s| s.span.end <= mention.span[0]);
                for s in p.sentences[first..].iter().take_while(|s| s.span.start < mention.span[1]) {
                    let first = s.words.partition_point(|w| w.span.start < mention.span[0]);
                    for word in s.words[first..].iter().take_while(|w| w.span.end <= mention.span[1]) {
                        if !names.contains(word.lower.as_str()) {
                            names.insert(word.lower.as_str().to_owned());
                        }
                    }
                }
            }
        }
        self.names = names;
        if self.format != Format::Fountain {
            self.dialogue = graph
                .dialogue
                .lines
                .iter()
                .flat_map(|line| &line.spoken_spans)
                .map(|&[a, b]| Span::new(a, b))
                .collect();
            self.dialogue.sort_unstable();
        }
        self.graph = Some(graph);
        Ok(())
    }

    #[cfg(feature = "graph")]
    pub fn ensure_graph(&mut self) {
        if self.graph.is_none() {
            let graph = narrative_graph::analyze_document(&self.prose, &Default::default())
                .expect("default Narrative Graph options are valid");
            self.set_graph(Arc::new(graph)).expect("upstream spans are valid");
        }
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
    pub fn in_dialogue(&self, span: Span) -> bool {
        let i = self.dialogue.partition_point(|d| d.end < span.end);
        self.dialogue.get(i).is_some_and(|d| d.contains(span))
    }
    pub fn section_title(&self, index: Option<usize>) -> &str {
        index.and_then(|i| self.headings.get(i)).map_or("(untitled)", |h| h.title.as_str())
    }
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
                | b'='
        )
    })
}
