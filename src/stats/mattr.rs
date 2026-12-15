use foldhash::{HashMap, HashMapExt};
use std::collections::VecDeque;

/// The number of different words among the last `size` read.
pub(crate) struct Window<'a> {
    size: usize,
    words: VecDeque<&'a str>,
    counts: HashMap<&'a str, usize>,
}

impl<'a> Window<'a> {
    pub(crate) fn new(size: usize) -> Self {
        Self { size, words: VecDeque::with_capacity(size + 1), counts: HashMap::new() }
    }

    /// Reads a word and returns how many are different once the window is full.
    pub(crate) fn push(&mut self, word: &'a str) -> Option<usize> {
        self.words.push_back(word);
        *self.counts.entry(word).or_default() += 1;
        if self.words.len() > self.size {
            let gone = self.words.pop_front().expect("the window is full");
            let left = self.counts.get_mut(gone).expect("counted on entry");
            *left -= 1;
            if *left == 0 {
                self.counts.remove(gone);
            }
        }
        (self.words.len() == self.size).then_some(self.counts.len())
    }
}

/// Moving-average type-token ratio. Unlike raw TTR it stays comparable across text lengths.
pub fn mattr<S: AsRef<str>>(words: &[S], window: usize) -> f64 {
    if words.len() <= window || window == 0 {
        return ttr(words);
    }
    let mut recent = Window::new(window);
    let total: usize = words.iter().filter_map(|word| recent.push(word.as_ref())).sum();
    total as f64 / ((words.len() - window + 1) as f64 * window as f64)
}

pub fn ttr<S: AsRef<str>>(words: &[S]) -> f64 {
    if words.is_empty() {
        return 0.0;
    }
    let unique: std::collections::HashSet<&str> = words.iter().map(AsRef::as_ref).collect();
    unique.len() as f64 / words.len() as f64
}
