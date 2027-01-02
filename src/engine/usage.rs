use super::{AnalysisEngine, FindingRef, Messages, TrackedFinding, WORDS_PER_JOB, overlaps};
use crate::analysis::{mixups, numerals};
use crate::{Paragraph, Span};
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

#[derive(Default)]
struct Observed {
    sentences: usize,
    word: usize,
    next_phrase: usize,
    counts: numerals::Counts,
}

enum Content {
    Digit(u8),
    Modal { trigger_end: usize, message: Arc<String> },
}

struct Candidate {
    span: Span,
    content: Content,
    id: Option<NonZeroU64>,
}

impl Candidate {
    fn project(&self, owner: u64, start: usize) -> Option<FindingRef<'_>> {
        let id = self.id?.get();
        let (rule, message) = match &self.content {
            Content::Digit(n) => ("numeral", numerals::spelling(usize::from(*n))),
            Content::Modal { message, .. } => ("homonym", message.as_str()),
        };
        Some(FindingRef {
            id,
            owner,
            rule,
            message,
            span: Span::new(start + self.span.start, start + self.span.end),
            related: None,
            replacement: None,
        })
    }
}

struct Owner {
    id: u64,
    slot: usize,
    hits: Vec<Candidate>,
}

impl Owner {
    fn discard(self, removed: &mut Vec<u64>, messages: &mut Messages) {
        for hit in self.hits {
            if let Content::Modal { message, .. } = hit.content {
                messages.release(&message);
            }
            removed.extend(hit.id.map(NonZeroU64::get));
        }
    }
}

#[derive(Default)]
struct Candidates {
    owners: Vec<Owner>,
    by_slot: Vec<Option<NonZeroU32>>,
    bytes: usize,
    active: bool,
    cursor: (usize, usize),
}

impl Candidates {
    fn index(&self, slot: usize) -> Option<usize> {
        self.by_slot.get(slot)?.map(|i| i.get() as usize - 1)
    }

    fn push(&mut self, p: &Paragraph, hit: Candidate) {
        let at = self.index(p.slot).unwrap_or_else(|| {
            if p.slot >= self.by_slot.len() {
                self.by_slot.resize(p.slot + 1, None);
            }
            let index = self.owners.len();
            self.owners.push(Owner { id: p.id, slot: p.slot, hits: Vec::with_capacity(1) });
            self.by_slot[p.slot] = NonZeroU32::new(u32::try_from(index + 1).expect("too many usage owners"));
            self.bytes += size_of::<Candidate>();
            index
        });
        let hits = &mut self.owners[at].hits;
        let capacity = hits.capacity();
        hits.push(hit);
        self.bytes += (hits.capacity() - capacity) * size_of::<Candidate>();
    }

    fn remove(&mut self, slot: usize, removed: &mut Vec<u64>, messages: &mut Messages) {
        let Some(index) = self.index(slot) else { return };
        let finished = self.cursor.0 == self.owners.len();
        let gone = self.owners.swap_remove(index);
        if let Some(moved) = self.owners.get(index) {
            self.by_slot[moved.slot] = self.by_slot[slot];
        }
        self.by_slot[slot] = None;
        if finished {
            self.cursor = (self.owners.len(), 0);
        } else if index <= self.cursor.0 {
            // A pending owner can have moved behind the cursor. Already issued IDs survive the rewind.
            self.cursor = (index, 0);
        }
        self.bytes -= gone.hits.capacity() * size_of::<Candidate>();
        gone.discard(removed, messages);
    }

    fn withdraw(&mut self, removed: &mut Vec<u64>) {
        if self.active {
            for owner in &mut self.owners {
                removed.extend(owner.hits.iter_mut().filter_map(|hit| hit.id.take().map(NonZeroU64::get)));
            }
            self.active = false;
            self.cursor = (0, 0);
        }
    }

    fn retained_bytes(&self) -> usize {
        self.bytes
            + self.owners.capacity() * size_of::<Owner>()
            + self.by_slot.capacity() * size_of::<Option<NonZeroU32>>()
    }
}

#[derive(Default)]
pub(super) struct Usage {
    observed: Vec<Observed>,
    total: numerals::Counts,
    digits: [Candidates; 2],
    modals: Candidates,
    pub(super) finished: bool,
}

impl Usage {
    pub(super) fn started(&self) -> bool {
        !self.observed.is_empty() || self.finished
    }

    pub(super) fn observed(&self, p: &Paragraph) -> bool {
        self.observed.get(p.slot).is_some_and(|state| state.sentences == p.sentence_count())
    }

    pub(super) fn retained_bytes(&self) -> usize {
        self.observed.capacity() * size_of::<Observed>()
            + self.modals.retained_bytes()
            + self.digits.iter().map(Candidates::retained_bytes).sum::<usize>()
    }

    pub(super) fn remove(&mut self, slot: usize, removed: &mut Vec<u64>, messages: &mut Messages) {
        if let Some(previous) = self.observed.get_mut(slot) {
            self.total -= std::mem::take(previous).counts;
        }
        self.modals.remove(slot, removed, messages);
        for group in &mut self.digits {
            group.remove(slot, removed, messages);
        }
    }

    pub(super) fn clear(&mut self, removed: &mut Vec<u64>, messages: &mut Messages) {
        for owner in self.modals.owners.drain(..) {
            owner.discard(removed, messages);
        }
        for group in &mut self.digits {
            group.withdraw(removed);
        }
        *self = Self::default();
    }

    pub(super) fn visit<'a>(&'a self, p: &Paragraph, visible: Option<Span>, visit: &mut impl FnMut(FindingRef<'a>)) {
        for group in [&self.modals, &self.digits[0], &self.digits[1]] {
            if !group.active {
                continue;
            }
            let Some(index) = group.index(p.slot) else { continue };
            for hit in &group.owners[index].hits {
                if let Some(found) = hit.project(p.id, p.span.start)
                    && visible.is_none_or(|v| overlaps(v, found.span))
                {
                    visit(found);
                }
            }
        }
    }
}

impl AnalysisEngine {
    pub(super) fn invalidate_speech_usage(&mut self, removed: &mut Vec<u64>) {
        let before = removed.len();
        self.usage.modals.withdraw(removed);
        self.finding_count -= removed.len() - before;
        self.usage.finished = false;
    }

    pub(super) fn observe_usage(&mut self, index: usize, added: &mut Vec<TrackedFinding>) -> bool {
        let p = &self.doc.paragraphs[index];
        let start = p.span.start;
        let relative = |span: Span| Span::new(span.start - start, span.end - start);
        let usage = &mut self.usage;
        if p.slot >= usage.observed.len() {
            usage.observed.resize_with(self.doc.slot_count, Observed::default);
        }
        let state = &mut usage.observed[p.slot];
        let mut independent = Vec::new();
        let mut remaining = WORDS_PER_JOB;
        usage.total -= state.counts;
        while remaining > 0 && state.sentences < p.sentence_count() {
            let sentence = self.doc.sentence(p, state.sentences);
            let end = (state.word + remaining).min(sentence.words.len());
            let words = state.word..end;
            mixups::candidates_in(&self.doc, sentence, words.clone(), &mut state.next_phrase, |finding, modal| {
                if let Some(trigger) = modal {
                    debug_assert_eq!(finding.span.start, trigger.start);
                    usage.modals.push(
                        p,
                        Candidate {
                            span: relative(finding.span),
                            content: Content::Modal {
                                trigger_end: trigger.end - start,
                                message: self.messages.intern(&finding.message),
                            },
                            id: None,
                        },
                    );
                } else {
                    independent.push(finding);
                }
            });
            state.counts.observe_words(&self.doc, sentence, words, |span, n| {
                usage.digits[span.len() - 1].push(
                    p,
                    Candidate {
                        span: relative(span),
                        content: Content::Digit(u8::try_from(n).expect("one or two digits")),
                        id: None,
                    },
                );
            });
            remaining -= end - state.word;
            if end == sentence.words.len() {
                state.sentences += 1;
                state.word = 0;
                state.next_phrase = 0;
            } else {
                state.word = end;
            }
        }
        usage.total += state.counts;
        let done = state.sentences == p.sentence_count();
        if done {
            self.counters.usage_paragraphs = self.counters.usage_paragraphs.saturating_add(1);
        }
        for finding in independent {
            self.store_local(index, finding, None, None, added);
        }
        done
    }

    pub(super) fn advance_usage(&mut self, added: &mut Vec<TrackedFinding>, removed: &mut Vec<u64>) -> bool {
        let usage = &mut self.usage;
        let mut remaining = WORDS_PER_JOB;
        let groups = usage
            .digits
            .iter_mut()
            .zip(usage.total.outliers())
            .chain([(&mut usage.modals, self.doc.complete_speech())]);
        for (group, active) in groups {
            if !active {
                let before = removed.len();
                group.withdraw(removed);
                self.finding_count -= removed.len() - before;
                continue;
            }
            group.active = true;
            for (at, owner) in group.owners.iter_mut().enumerate().skip(group.cursor.0) {
                let start = self.doc.paragraphs[self.doc.paragraph_index(owner.id)].span.start;
                for (i, hit) in owner.hits.iter_mut().enumerate().skip(group.cursor.1) {
                    if remaining == 0 {
                        group.cursor = (at, i);
                        return false;
                    }
                    remaining -= 1;
                    if hit.id.is_some() {
                        continue;
                    }
                    if let Content::Modal { trigger_end, .. } = hit.content
                        && self.doc.overlaps_dialogue(Span::new(start + hit.span.start, start + trigger_end))
                    {
                        continue;
                    }
                    hit.id = NonZeroU64::new(self.next_finding);
                    self.next_finding += 1;
                    self.finding_count += 1;
                    added.push(hit.project(owner.id, start).expect("assigned a finding ID").tracked());
                }
                group.cursor = (at + 1, 0);
            }
        }
        usage.finished = true;
        self.counters.global_passes = self.counters.global_passes.saturating_add(1);
        true
    }
}
