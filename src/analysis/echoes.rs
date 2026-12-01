use std::collections::{HashMap, HashSet};

use schemars::JsonSchema;
use serde::Serialize;

use crate::document::Document;
use crate::lexicon::{Lexicons, WordSet};
use crate::span::Span;

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Echo {
    pub word: String,
    pub first: Span,
    pub second: Span,
    pub distance: usize,
}

/// Words that are always capitalized except at the start of a sentence (names, places).
pub fn proper_nouns(doc: &Document) -> HashSet<&str> {
    #[cfg(feature = "graph")]
    {
        doc.names.iter().map(String::as_str).collect()
    }
    #[cfg(not(feature = "graph"))]
    {
        let _ = doc;
        HashSet::new()
    }
}

/// A content word reappearing within `window` words of its previous use.
pub fn echoes(
    doc: &Document,
    lex: &Lexicons,
    window: usize,
    min_length: usize,
    ignore: &WordSet,
    include_names: bool,
) -> Vec<Echo> {
    let names = if include_names { HashSet::new() } else { proper_nouns(doc) };
    let mut last: HashMap<&str, (usize, Span)> = HashMap::new();
    let mut out = Vec::new();
    for (i, w) in doc.words().enumerate() {
        if w.lower.chars().count() < min_length
            || lex.stopwords.contains(&w.lower)
            || ignore.contains(&w.lower)
            || names.contains(w.lower.as_str())
        {
            continue;
        }
        let key = doc.stem(w);
        if let Some(&(j, span)) = last.get(key)
            && i - j <= window
        {
            out.push(Echo { word: key.to_owned(), first: span, second: w.span, distance: i - j });
        }
        last.insert(key, (i, w.span));
        if last.len() > window.saturating_mul(2).saturating_add(64) {
            last.retain(|_, (previous, _)| i - *previous <= window);
        }
    }
    out
}

#[derive(Clone, PartialEq, Eq)]
struct Previous {
    owner: u64,
    span: Span,
    distance: isize,
}
type Context = HashMap<std::sync::Arc<String>, Previous>;
struct CachedEcho {
    word: std::sync::Arc<String>,
    first_owner: u64,
    first: Span,
    second: Span,
    distance: usize,
}
struct CachedParagraph {
    incoming: Context,
    outgoing: Context,
    echoes: Vec<CachedEcho>,
}

/// Word-window state is relative to paragraph origins. Propagation stops exactly
/// when the incoming state and the remaining paragraph order converge.
pub(crate) struct EchoIndex {
    window: usize,
    min_length: usize,
    include_names: bool,
    names: HashSet<String>,
    order: Vec<u64>,
    paragraphs: HashMap<u64, CachedParagraph>,
}
impl EchoIndex {
    pub(crate) fn new(window: usize, min_length: usize, include_names: bool) -> Self {
        Self { window, min_length, include_names, names: HashSet::new(), order: Vec::new(), paragraphs: HashMap::new() }
    }
    pub(crate) fn refresh(&mut self, doc: &Document, lex: &Lexicons) -> usize {
        let names: HashSet<String> = if self.include_names {
            HashSet::new()
        } else {
            proper_nouns(doc).into_iter().map(str::to_owned).collect()
        };
        if names != self.names {
            self.paragraphs.clear();
            self.order.clear();
            self.names = names;
        }
        let order: Vec<_> = doc.paragraphs.iter().map(|p| p.id).collect();
        let prefix = order.iter().zip(&self.order).take_while(|(a, b)| a == b).count();
        let suffix =
            order[prefix..].iter().rev().zip(self.order[prefix..].iter().rev()).take_while(|(a, b)| a == b).count();
        let mut state = if prefix == 0 { Context::new() } else { self.paragraphs[&order[prefix - 1]].outgoing.clone() };
        let mut recomputed = 0;
        for (index, p) in doc.paragraphs.iter().enumerate().skip(prefix) {
            if index >= order.len() - suffix
                && self.paragraphs.get(&p.id).is_some_and(|cached| cached.incoming == state)
            {
                break;
            }
            let incoming = state.clone();
            let mut echoes = Vec::new();
            let mut words = 0;
            for (i, w) in p.sentences.iter().flat_map(|s| &s.words).enumerate() {
                words = i + 1;
                if w.lower.chars().count() < self.min_length
                    || lex.stopwords.contains(&w.lower)
                    || self.names.contains(w.lower.as_str())
                {
                    continue;
                }
                let key = doc.stem_identity(w);
                let span = Span::new(w.span.start - p.span.start, w.span.end - p.span.start);
                if let Some(previous) = state.get(&key) {
                    let distance = previous.distance + i as isize;
                    if distance >= 0 && distance as usize <= self.window {
                        echoes.push(CachedEcho {
                            word: key.clone(),
                            first_owner: previous.owner,
                            first: previous.span,
                            second: span,
                            distance: distance as usize,
                        });
                    }
                }
                state.insert(key, Previous { owner: p.id, span, distance: -(i as isize) });
                // Amortized expiration bounds scratch space even in a single huge paragraph.
                if state.len() > self.window.saturating_mul(2).saturating_add(64) {
                    state.retain(|_, last| (last.distance + i as isize) as usize <= self.window);
                }
            }
            state.retain(|_, last| {
                last.distance += words as isize;
                last.distance >= 0 && last.distance as usize <= self.window
            });
            self.paragraphs.insert(p.id, CachedParagraph { incoming, outgoing: state.clone(), echoes });
            recomputed += 1;
        }
        let live: HashSet<_> = order.iter().copied().collect();
        self.paragraphs.retain(|id, _| live.contains(id));
        self.order = order;
        recomputed
    }
    pub(crate) fn echoes(&self, doc: &Document) -> Vec<Echo> {
        let origins: HashMap<_, _> = doc.paragraphs.iter().map(|p| (p.id, p.span.start)).collect();
        let mut out = Vec::new();
        for p in &doc.paragraphs {
            for echo in &self.paragraphs[&p.id].echoes {
                let first = origins[&echo.first_owner];
                out.push(Echo {
                    word: echo.word.as_str().to_owned(),
                    first: Span::new(first + echo.first.start, first + echo.first.end),
                    second: Span::new(p.span.start + echo.second.start, p.span.start + echo.second.end),
                    distance: echo.distance,
                });
            }
        }
        out
    }
    pub(crate) fn retained_bytes(&self) -> usize {
        self.order.capacity() * std::mem::size_of::<u64>()
            + self
                .paragraphs
                .values()
                .map(|p| {
                    (p.incoming.capacity() + p.outgoing.capacity())
                        * (std::mem::size_of::<Previous>() + std::mem::size_of::<std::sync::Arc<String>>() + 1)
                        + p.echoes.capacity() * std::mem::size_of::<CachedEcho>()
                })
                .sum::<usize>()
    }
}
