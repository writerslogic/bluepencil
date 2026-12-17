//! Names and dialogue read chapter by chapter, so an edit re-extracts only the chapters it touched.
use crate::{Document, Span};
use foldhash::{HashMap, HashSet};
use narrative_graph::MentionKind;
use std::hash::BuildHasher;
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
}

impl Evidence {
    fn read(chapter: &str, options: &narrative_graph::Options) -> Result<Self, String> {
        let graph = narrative_graph::analyze_names_and_dialogue(chapter, options).map_err(|err| err.to_string())?;
        // Narrative Graph refuses text long before its offsets outgrow 32 bits.
        let offsets = |span: [usize; 2]| span.map(|at| at as u32);
        let names = graph.mentions.iter().filter(|m| m.kind == MentionKind::Name).map(|m| offsets(m.span));
        let spoken = graph.dialogue.lines.iter().flat_map(|line| &line.spoken_spans).map(|&span| offsets(span));
        Ok(Self { names: names.collect(), spoken: spoken.collect() })
    }
}

/// Evidence by chapter text, with a resumable pass over one revision. Chapters are keyed by text
/// alone, so a reader serves one cast: the engine starts a new reader when the cast changes.
#[derive(Debug, Default)]
pub(crate) struct ChapterReader {
    read: HashMap<u64, Result<Evidence, String>>,
    pass: Option<Pass>,
}

#[derive(Debug)]
struct Pass {
    chapters: Vec<(u64, Span)>,
    next: usize,
}

pub(crate) enum Progress {
    /// How many chapters were read.
    Extracted(usize),
    Finished,
}

impl ChapterReader {
    /// Abandons a pass whose spans an edit has moved. Extracted chapters stay cached.
    pub(crate) fn interrupt(&mut self) {
        self.pass = None;
    }

    /// Reads up to `limit` chapters that are not cached. The last call gives `doc` its evidence.
    pub(crate) fn advance(&mut self, doc: &mut Document, limit: usize) -> Progress {
        let pass = self.pass.get_or_insert_with(|| Pass {
            chapters: chapters(doc).into_iter().map(|span| (key(span.slice(&doc.prose)), span)).collect(),
            next: 0,
        });
        let mut unread: Vec<(u64, &str)> = Vec::new();
        while let Some(&(key, span)) = pass.chapters.get(pass.next)
            && unread.len() < limit
        {
            pass.next += 1;
            if !self.read.contains_key(&key) && unread.iter().all(|(other, _)| *other != key) {
                unread.push((key, span.slice(&doc.prose)));
            }
        }
        if !unread.is_empty() {
            let found = read_all(&unread, &doc.graph_options());
            let extracted = found.iter().filter(|evidence| evidence.is_ok()).count();
            self.read.extend(unread.iter().map(|(key, _)| *key).zip(found));
            return Progress::Extracted(extracted);
        }
        let pass = self.pass.take().expect("the pass was started above");
        let live: HashSet<_> = pass.chapters.iter().map(|(key, _)| *key).collect();
        self.read.retain(|key, _| live.contains(key));
        let mut read = Vec::with_capacity(pass.chapters.len());
        for (key, span) in &pass.chapters {
            match &self.read[key] {
                Ok(evidence) => read.push((evidence, span.start)),
                Err(err) => doc.graph_error = Some(err.clone()),
            }
        }
        doc.set_chapters(read);
        Progress::Finished
    }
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
fn read_all(chapters: &[(u64, &str)], options: &narrative_graph::Options) -> Vec<Result<Evidence, String>> {
    let results: Vec<OnceLock<_>> = chapters.iter().map(|_| OnceLock::new()).collect();
    let next = AtomicUsize::new(0);
    let read_next = || {
        let at = next.fetch_add(1, Relaxed);
        let Some((_, text)) = chapters.get(at) else { return false };
        results[at].set(Evidence::read(text, options)).expect("each chapter is taken once");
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

/// Identifies a chapter by its text, so moving one or editing another leaves it cached.
fn key(text: &str) -> u64 {
    foldhash::quality::FixedState::default().hash_one(text)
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
