use super::{Finding, pov, tense};
use crate::{Document, SentenceRef, Span};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Signal {
    Tense,
    Person,
}

/// A word that shows the tense or person of its sentence.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Mark {
    /// Its index among the words of the paragraph.
    word: u32,
    signal: Signal,
    class: u8,
}

impl Mark {
    pub(crate) fn all<'a>(sentences: impl Iterator<Item = SentenceRef<'a>>) -> Box<[Self]> {
        let mut marks = Vec::new();
        let mut index = 0;
        for sentence in sentences {
            for word in sentence.words {
                let tense = tense::signal(word.lower).map(|class| (Signal::Tense, class));
                if let Some((signal, class)) = tense.or_else(|| Some((Signal::Person, pov::signal(word.lower)?))) {
                    marks.push(Self { word: index, signal, class: class as u8 });
                }
                index += 1;
            }
        }
        marks.into()
    }
}

struct Run {
    class: usize,
    count: usize,
    span: Span,
}

/// A document with fewer classified sentences than this, or a smaller share of them in its main tense
/// or person, has no baseline to drift from.
pub(crate) const MIN_SENTENCES: usize = 12;
pub(crate) const MIN_DOMINANCE: usize = 80;

pub(crate) struct DriftStream {
    signal: Signal,
    min_run: usize,
    min_sentences: usize,
    min_dominance: usize,
    cursor: (usize, usize, usize),
    /// Words of the paragraph already read, and its marks.
    read: usize,
    mark: usize,
    sentence: [usize; 3],
    counts: [usize; 3],
    /// Separate stretches of first-person narration; a lone intrusion is one, a narrator recurs.
    first_runs: usize,
    section: Option<usize>,
    active: Option<Run>,
    runs: Vec<Run>,
    next: usize,
    dominant: Option<usize>,
}

impl DriftStream {
    pub(crate) fn new(signal: Signal, min_run: usize, min_sentences: usize, min_dominance: usize) -> Self {
        Self {
            signal,
            min_run,
            min_sentences,
            min_dominance,
            cursor: (0, 0, 0),
            read: 0,
            mark: 0,
            sentence: [0; 3],
            counts: [0; 3],
            first_runs: 0,
            section: None,
            active: None,
            runs: Vec::new(),
            next: 0,
            dominant: None,
        }
    }

    fn finish_run(&mut self) {
        if let Some(run) = self.active.take()
            && run.count >= self.min_run
        {
            self.runs.push(run);
        }
    }

    fn finish_sentence(&mut self, span: Span, section: Option<usize>) {
        if self.section != section {
            self.finish_run();
            self.section = section;
        }
        let hits = std::mem::take(&mut self.sentence);
        let max = hits.iter().copied().max().unwrap_or(0);
        if max == 0 || hits.iter().filter(|&&count| count == max).count() > 1 {
            return;
        }
        let class = hits.iter().position(|&count| count == max).expect("nonzero highest count");
        self.counts[class] += 1;
        if let Some(run) = &mut self.active
            && run.class == class
        {
            run.count += 1;
            run.span.end = span.end;
        } else {
            self.finish_run();
            self.first_runs += usize::from(class == 0);
            self.active = Some(Run { class, count: 1, span });
        }
    }

    /// Third-person pronouns outnumber "I" even in first-person books, so a recurring share decides.
    fn first_person_narrator(&self) -> bool {
        self.first_runs >= 3 && self.counts[0] * 10 >= self.counts.iter().sum::<usize>()
    }

    pub(crate) fn advance(&mut self, doc: &Document, mut budget: usize, out: &mut Vec<Finding>) -> bool {
        while budget > 0 {
            if let Some(dominant) = self.dominant {
                let Some(run) = self.runs.get(self.next) else { return true };
                self.next += 1;
                budget -= 1;
                // A first-person narrator describes other people; only second person departs from it.
                let narrated = matches!(self.signal, Signal::Person) && dominant == 0 && run.class == 2;
                if run.class != dominant && !narrated {
                    let (rule, class, unit) = match self.signal {
                        Signal::Tense => ("tense-drift", ["Past", "Present"][run.class], "tense"),
                        Signal::Person => ("pov-drift", ["First", "Second", "Third"][run.class], "person"),
                    };
                    out.push(Finding {
                        rule,
                        message: format!("{} sentences drift into {class} {unit}", run.count),
                        span: run.span,
                    });
                }
                continue;
            }
            let (p, s, w) = self.cursor;
            let Some(paragraph) = doc.paragraphs.get(p) else {
                self.finish_run();
                let dominant = match self.signal {
                    Signal::Tense => usize::from(self.counts[1] > self.counts[0]),
                    Signal::Person if self.first_person_narrator() => 0,
                    Signal::Person => (0..3).max_by_key(|&i| self.counts[i]).expect("three person classes"),
                };
                self.dominant = Some(dominant);
                let total = self.counts.iter().sum::<usize>();
                if total < self.min_sentences || self.counts[dominant] * 100 < total * self.min_dominance {
                    return true;
                }
                budget -= 1;
                continue;
            };
            let sentence = doc.sentence(paragraph, s);
            let unread = sentence.words.len() - w;
            let read = unread.min(budget);
            let marks = &paragraph.marks(doc)[self.mark..];
            for mark in marks.iter().take_while(|mark| (mark.word as usize) < self.read + read) {
                self.mark += 1;
                if mark.signal != self.signal {
                    continue;
                }
                let span = paragraph.word_span(mark.word as usize);
                if !doc.in_dialogue(span) && !paragraph.quoted_at(span.start) {
                    self.sentence[usize::from(mark.class)] += 1;
                }
            }
            self.read += read;
            budget -= read.max(1);
            self.cursor = if read < unread {
                (p, s, w + read)
            } else {
                self.finish_sentence(sentence.span, paragraph.section);
                if s + 1 < paragraph.sentence_count() {
                    (p, s + 1, 0)
                } else {
                    (self.read, self.mark) = (0, 0);
                    (p + 1, 0, 0)
                }
            };
        }
        false
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.runs.capacity() * size_of::<Run>()
    }

    pub(crate) fn counts(&self) -> [usize; 3] {
        self.counts
    }

    pub(crate) fn dominant(&self) -> usize {
        self.dominant.expect("drift baseline has completed")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_marks_follow_a_shift_during_single_word_advances() {
        let text = "She walked home. She rested. He waited.\n\nI am here. I am ready.";
        let mut doc = Document::mechanical("test", text, crate::Format::Plain);
        let scan = |doc: &Document, third| {
            let mut stream = DriftStream::new(Signal::Person, 2, 5, 60);
            let mut out = Vec::new();
            while !stream.advance(doc, 1, &mut out) {}
            assert_eq!(stream.counts(), [2, 0, third]);
            assert_eq!(out.len(), 1);
            assert_eq!(doc.text(out[0].span), "I am here. I am ready.");
        };
        scan(&doc, 3);
        let owner = doc.paragraphs[1].id;
        doc.replace(Span::new(0, 0), "🌊 They sailed.\n\n").unwrap();
        assert_eq!(doc.paragraphs[2].id, owner);
        scan(&doc, 4);
    }
}
