//! Names and dialogue read chapter by chapter, so an edit re-extracts only the chapters it touched.
use crate::{Document, Span};
use narrative_graph::{ChapterPosition, Series};
use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};

/// Chapters close at the first section break or anchor paragraph past the minimum, and before the
/// maximum. Dialogue read this way differs from a whole-document reading by a few spans a novel;
/// speakers differ far more, so they are not taken from here.
const MIN_BYTES: usize = 8 * 1024;
const MAX_BYTES: usize = 32 * 1024;
/// One paragraph in this many is an anchor.
const ANCHOR_INTERVAL: u32 = 16;

/// Narrative Graph's per-chapter extraction cache, with a resumable pass over one revision.
#[derive(Default)]
pub(crate) struct ChapterReader {
    series: Series,
    pass: Option<Pass>,
}

struct Pass {
    chapters: Vec<(ChapterPosition, Span)>,
    next: usize,
}

pub(crate) enum Progress {
    Extracted,
    Finished,
}

impl ChapterReader {
    /// Abandons a pass whose spans an edit has moved. Extracted chapters stay cached.
    pub(crate) fn interrupt(&mut self) {
        self.pass = None;
    }

    /// Extracts at most one chapter that is not cached. The last call gives `doc` its evidence.
    pub(crate) fn advance(&mut self, doc: &mut Document) -> Progress {
        let pass = self.pass.get_or_insert_with(|| Pass {
            chapters: chapters(doc).into_iter().map(|span| (position(span.slice(&doc.prose)), span)).collect(),
            next: 0,
        });
        while let Some(&(position, span)) = pass.chapters.get(pass.next) {
            pass.next += 1;
            // The position already identifies the text, so every chapter is at its first revision.
            match self.series.update_chapter(position, 0, span.slice(&doc.prose)) {
                Ok(false) => {}
                Ok(true) => return Progress::Extracted,
                Err(err) => doc.graph_error = Some(err.to_string()),
            }
        }
        let pass = self.pass.take().expect("the pass was started above");
        let live: BTreeSet<_> = pass.chapters.iter().map(|(position, _)| *position).collect();
        let stale: Vec<_> = self.series.chapters().map(|(at, _)| at).filter(|at| !live.contains(at)).collect();
        for position in stale {
            self.series.remove_chapter(position);
        }
        let read = pass.chapters.iter().filter_map(|(at, span)| Some((self.series.chapter(*at)?, span.start)));
        doc.set_chapters(read);
        Progress::Finished
    }
}

impl std::fmt::Debug for ChapterReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChapterReader").field("chapters", &self.series.chapters().count()).finish_non_exhaustive()
    }
}

/// Identifies a chapter by its text, so moving one or editing another leaves it cached.
fn position(text: &str) -> ChapterPosition {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    let hash = hasher.finish();
    ChapterPosition { book: (hash >> 32) as u32, chapter: hash as u32 }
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
