use foldhash::{HashMap, HashMapExt, HashSet};
use std::collections::VecDeque;

/// The number of different words among the last `size` read.
pub(crate) struct Window {
    size: usize,
    recent: VecDeque<usize>,
    /// Uses of each numbered word within the window.
    counts: Vec<usize>,
    different: usize,
}

impl Window {
    pub(crate) fn new(size: usize) -> Self {
        let recent = VecDeque::with_capacity(size + 1);
        Self { size, recent, counts: Vec::new(), different: 0 }
    }

    /// Reads a word and returns how many are different once the window is full.
    pub(crate) fn push(&mut self, number: usize) -> Option<usize> {
        if number >= self.counts.len() {
            self.counts.resize(number + 1, 0);
        }
        self.recent.push_back(number);
        self.different += usize::from(self.counts[number] == 0);
        self.counts[number] += 1;
        if self.recent.len() > self.size {
            let gone = self.recent.pop_front().expect("the window is full");
            self.counts[gone] -= 1;
            self.different -= usize::from(self.counts[gone] == 0);
        }
        (self.recent.len() == self.size).then_some(self.different)
    }
}

/// Moving-average type-token ratio. Unlike raw TTR it stays comparable across text lengths.
pub fn mattr<S: AsRef<str>>(words: &[S], window: usize) -> f64 {
    spellings(words.iter().map(AsRef::as_ref), words.len(), window).1
}

pub fn ttr<S: AsRef<str>>(words: &[S]) -> f64 {
    mattr(words, 0)
}

pub(crate) fn ratio(unique: usize, words: usize) -> f64 {
    if words == 0 { 0.0 } else { unique as f64 / words as f64 }
}

/// Distinct spellings and MATTR for input without a common symbol table.
pub(crate) fn spellings<'a>(words: impl Iterator<Item = &'a str>, len: usize, window: usize) -> (usize, f64) {
    if len <= window || window == 0 {
        let unique = words.collect::<HashSet<_>>().len();
        return (unique, ratio(unique, len));
    }
    let mut numbers = HashMap::new();
    let symbols = words.map(|word| {
        let next = numbers.len();
        *numbers.entry(word).or_insert(next)
    });
    let score = moving(symbols, len, window);
    (numbers.len(), score)
}

pub(crate) fn moving(symbols: impl Iterator<Item = usize>, len: usize, window: usize) -> f64 {
    let mut recent = Window::new(window);
    let total: u64 = symbols.filter_map(|number| recent.push(number)).map(|count| count as u64).sum();
    total as f64 / ((len - window + 1) as f64 * window as f64)
}

#[test]
fn window_totals_can_exceed_32_bits() {
    let size = 65_536;
    let symbols = (0..size).chain(0..size);
    assert_eq!(moving(symbols, 2 * size, size), 1.0);
}
