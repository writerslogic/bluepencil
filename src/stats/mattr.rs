use foldhash::{HashMap, HashMapExt};
use std::collections::VecDeque;

/// The number of different words among the last `size` read.
pub(crate) struct Window<'a> {
    size: usize,
    /// Each word by the order in which it first appeared.
    numbers: HashMap<&'a str, usize>,
    recent: VecDeque<usize>,
    /// Uses of each numbered word within the window.
    counts: Vec<usize>,
    different: usize,
}

impl<'a> Window<'a> {
    pub(crate) fn new(size: usize) -> Self {
        let recent = VecDeque::with_capacity(size + 1);
        Self { size, numbers: HashMap::new(), recent, counts: Vec::new(), different: 0 }
    }

    /// Reads a word and returns how many are different once the window is full.
    pub(crate) fn push(&mut self, word: &'a str) -> Option<usize> {
        let number = *self.numbers.entry(word).or_insert(self.counts.len());
        if number == self.counts.len() {
            self.counts.push(0);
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
