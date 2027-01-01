//! Names and dialogue read chapter by chapter, so an edit re-extracts only the chapters it touched.
use crate::{Document, EvidenceGap, Span};
use foldhash::{HashMap, HashSet, HashSetExt};
use narrative_graph::MentionKind;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Chapters close at the first section break or anchor paragraph past the minimum, and before the
/// maximum. Dialogue read this way differs from a whole-document reading by a few spans a novel;
/// speakers differ far more, so they are not taken from here.
const MIN_BYTES: usize = 8 * 1024;
const MAX_BYTES: usize = 32 * 1024;
/// One paragraph in this many is an anchor.
const ANCHOR_INTERVAL: u32 = 16;

/// What the rules need from a chapter's graph: offsets of its name mentions and spoken passages.
#[derive(Debug)]
pub(crate) struct Evidence {
    pub names: Box<[[u32; 2]]>,
    pub spoken: Box<[[u32; 2]]>,
    gaps: Vec<EvidenceGap>,
}

impl Evidence {
    fn read(
        chapter: &str,
        options: &narrative_graph::Options,
        context: &narrative_graph::Context,
    ) -> Result<Self, &'static str> {
        let offsets = |span: [usize; 2]| -> Result<[u32; 2], &'static str> {
            Ok([
                u32::try_from(span[0]).map_err(|_| "Graph offset overflow")?,
                u32::try_from(span[1]).map_err(|_| "Graph offset overflow")?,
            ])
        };
        let names = |mentions: &[narrative_graph::CharacterMention]| {
            mentions
                .iter()
                .filter(|m| m.kind == MentionKind::Name)
                .map(|m| offsets(m.span))
                .collect::<Result<Box<[_]>, _>>()
        };
        if chapter.len() > narrative_graph::error::TEXT_LIMIT {
            let read = narrative_graph::analyze_long_document_in(chapter, options, context, &[], Default::default())
                .map_err(|_| "Graph section read failed")?;
            let pieces = crate::graph_input::project(chapter, chapter, &read.document)?;
            return Ok(Self {
                names: names(&read.document.mentions)?,
                spoken: pieces.iter().map(|p| offsets([p.span.start, p.span.end])).collect::<Result<_, _>>()?,
                gaps: crate::graph_input::gaps(chapter, chapter, &read.gaps)?,
            });
        }
        let graph = narrative_graph::analyze_names_and_dialogue_in(chapter, options, context)
            .map_err(|_| "Graph chapter read failed")?;
        crate::graph_input::validate(chapter, chapter, &graph.mentions, &graph.dialogue)?;
        let spoken = graph.dialogue.spoken_passages().map(|(span, _)| offsets(span)).collect::<Result<_, _>>()?;
        Ok(Self { names: names(&graph.mentions)?, spoken, gaps: Vec::new() })
    }
}

type ChapterResult = Result<Evidence, &'static str>;

/// An engine resets this cache on every change to the reader's inputs.
#[derive(Debug, Default)]
pub(crate) struct ChapterReader {
    read: HashMap<Arc<str>, ChapterResult>,
    pass: Option<Pass>,
    bytes: usize,
}

#[derive(Debug)]
struct Pass {
    chapters: Vec<Span>,
    next: usize,
}

pub(crate) enum Progress {
    Extracted(usize),
    Finished,
}

impl ChapterReader {
    pub(crate) fn interrupt(&mut self) {
        self.pass = None;
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.bytes + self.pass.as_ref().map_or(0, |pass| pass.chapters.capacity() * size_of::<Span>())
    }

    /// Reads up to `limit` chapters. The last call installs only the current revision.
    pub(crate) fn advance(
        &mut self,
        doc: &mut Document,
        limit: usize,
        cancel: &Arc<std::sync::atomic::AtomicBool>,
    ) -> Progress {
        let pass = self.pass.get_or_insert_with(|| Pass { chapters: chapters(doc), next: 0 });
        // An editor can interrupt every pass before it reaches the last chapter.
        if pass.next == 0 && !self.read.is_empty() {
            let live: HashSet<_> = pass.chapters.iter().map(|span| span.slice(&doc.prose)).collect();
            self.read.retain(|text, value| {
                let keep = value.is_ok() && live.contains(text.as_ref());
                if !keep {
                    self.bytes -= cost(text, value);
                }
                keep
            });
        }
        let mut unread = Vec::new();
        let mut distinct = HashSet::new();
        while let Some(&span) = pass.chapters.get(pass.next)
            && unread.len() < limit
        {
            pass.next += 1;
            let text = span.slice(&doc.prose);
            if !self.read.contains_key(text) && distinct.insert(text) {
                unread.push(text);
            }
        }
        if !unread.is_empty() {
            let context = doc.cast.context().with_threads(1).with_cancellation(Arc::clone(cancel));
            let found = read_all(&unread, &doc.graph_options(), &context);
            let attempts = found.len();
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                self.interrupt();
                return Progress::Extracted(attempts);
            }
            for (text, result) in unread.into_iter().zip(found) {
                self.bytes += cost(text, &result);
                self.read.insert(Arc::from(text), result);
            }
            return Progress::Extracted(attempts);
        }
        let pass = self.pass.take().expect("the pass was started above");
        let mut read = Vec::with_capacity(pass.chapters.len());
        let mut gaps = Vec::new();
        let mut error = None;
        for span in pass.chapters {
            match &self.read[span.slice(&doc.prose)] {
                Ok(evidence) => {
                    read.push((evidence, span.start));
                    gaps.extend(evidence.gaps.iter().map(|g| EvidenceGap {
                        span: Span::new(g.span.start + span.start, g.span.end + span.start),
                        reason: g.reason,
                    }));
                }
                Err(err) => {
                    gaps.push(EvidenceGap { span, reason: "failed" });
                    error = Some((*err).to_owned());
                }
            }
        }
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Progress::Extracted(0);
        }
        doc.graph_error = error;
        doc.set_chapters(read, gaps);
        self.read.retain(|text, value| {
            if value.is_err() {
                self.bytes -= cost(text, value);
            }
            value.is_ok()
        });
        Progress::Finished
    }
}

fn cost(text: &str, result: &ChapterResult) -> usize {
    size_of::<(Arc<str>, ChapterResult)>()
        + text.len()
        + result.as_ref().map_or(0, |e| {
            (e.names.len() + e.spoken.len()) * size_of::<[u32; 2]>() + e.gaps.capacity() * size_of::<EvidenceGap>()
        })
}

/// Threads reading chapters in this process, so documents parsed side by side share the cores.
static READERS: AtomicUsize = AtomicUsize::new(0);

struct Reader;

impl Reader {
    fn start() -> Self {
        READERS.fetch_add(1, Relaxed);
        Self
    }

    fn spare() -> Option<Self> {
        let reader = Self::start();
        (READERS.load(Relaxed) <= cores()).then_some(reader)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        READERS.fetch_sub(1, Relaxed);
    }
}

/// One where the platform has no threads, as in a browser.
fn cores() -> usize {
    static CORES: OnceLock<usize> = OnceLock::new();
    *CORES.get_or_init(|| std::thread::available_parallelism().map_or(1, usize::from))
}

/// How many chapters could be read at once now, counting the caller's own thread.
pub(crate) fn capacity() -> usize {
    cores().saturating_sub(READERS.load(Relaxed)).max(1)
}

/// Reads chapters on the caller's thread and on any cores that are or become idle.
fn read_all(
    chapters: &[&str],
    options: &narrative_graph::Options,
    context: &narrative_graph::Context,
) -> Vec<ChapterResult> {
    let results: Vec<OnceLock<_>> = chapters.iter().map(|_| OnceLock::new()).collect();
    let next = AtomicUsize::new(0);
    let read_next = || {
        let at = next.fetch_add(1, Relaxed);
        let Some(text) = chapters.get(at) else { return false };
        results[at].set(Evidence::read(text, options, context)).expect("each chapter is taken once");
        true
    };
    std::thread::scope(|scope| {
        let _reader = Reader::start();
        loop {
            while next.load(Relaxed) + 1 < chapters.len()
                && let Some(reader) = Reader::spare()
            {
                scope.spawn(|| {
                    let _reader = reader;
                    while read_next() {}
                });
            }
            if !read_next() {
                break;
            }
        }
    });
    results.into_iter().map(|result| result.into_inner().expect("every chapter was read")).collect()
}

/// Boundaries depend only on nearby text, so they fall in the same places after a distant edit.
fn chapters(doc: &Document) -> Vec<Span> {
    let mut chapters = Vec::new();
    let Some(first) = doc.paragraphs.first() else { return chapters };
    let mut start = first.span.start;
    for pair in doc.paragraphs.windows(2) {
        let (last, next) = (&pair[0], &pair[1]);
        let natural =
            || last.section != next.section || next.opens_outside_quotes() && anchor(next.span.slice(&doc.prose));
        if next.span.end - start > MAX_BYTES || last.span.end - start >= MIN_BYTES && natural() {
            chapters.push(Span::new(start, last.span.end));
            start = next.span.start;
        }
    }
    chapters.push(Span::new(start, doc.paragraphs[doc.paragraphs.len() - 1].span.end));
    chapters
}

/// FNV-1a over the paragraph's opening, which is the same on every platform and toolchain.
fn anchor(paragraph: &str) -> bool {
    let opening = paragraph.bytes().take(64);
    let hash = opening.fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    (hash ^ (hash >> 16)).is_multiple_of(ANCHOR_INTERVAL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    #[test]
    fn interrupted_reads_reuse_only_current_chapters() {
        let mut reader = ChapterReader::default();
        let cancel = Arc::default();
        for say in ["Go", "No", "So"] {
            let mut doc = Document::mechanical("edit", format!("“{say},” she said."), Format::Plain);
            assert!(matches!(reader.advance(&mut doc, 1, &cancel), Progress::Extracted(1)));
            assert!(!doc.has_evidence());
            assert_eq!(reader.read.len(), 1);
            assert_eq!(reader.bytes, cost(&doc.prose, &reader.read[doc.prose.as_str()]));
            reader.interrupt();
        }
        let mut doc = Document::mechanical("edit", "“So,” she said.", Format::Plain);
        assert!(matches!(reader.advance(&mut doc, 1, &cancel), Progress::Finished));
        assert!(doc.has_evidence());
        assert_eq!(doc.dialogue.len(), 1);
    }
}
