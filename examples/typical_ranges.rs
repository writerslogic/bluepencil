//! Builds `data/typical_ranges.rs`: where each style measure falls in published novels, and how
//! many words a passage needs before that says anything. `docs/src/quality.md` gives the method.
//!
//!     cargo run --release --no-default-features --example typical_ranges -- target/fiction [--write]
//!
//! The directory holds the novels `benchmarks/quality/fiction.py` fetched.

use std::fmt::Write;
use std::path::Path;

use bluepencil::analysis::stylometry::{CHART_WINDOW, Stylometry, measure_paragraphs, passages, value};
use bluepencil::{Document, Format, Lexicons};

/// Every measure `value` knows except `/dialogue`, which runs from none to all in published fiction.
const MEASURES: [&str; 28] = [
    "/word_length",
    "/long_words",
    "/function_words",
    "/contractions",
    "/sentence_words/mean",
    "/sentence_variation",
    "/mtld",
    "/hdd",
    "/yule_k",
    "/vocabulary/mattr",
    "/vocabulary/simpson_d",
    "/characters/letter_entropy",
    "/openings/pronoun",
    "/openings/article",
    "/openings/conjunction",
    "/openings/fronted",
    "/openings/ing",
    "/openings/ly",
    "/punctuation/commas",
    "/punctuation/semicolons",
    "/punctuation/colons",
    "/punctuation/dashes",
    "/punctuation/ellipses",
    "/punctuation/questions",
    "/punctuation/exclamations",
    "/punctuation/parentheses",
    "/markers/modals",
    "/markers/connectives",
];

const LENGTHS: [usize; 14] = [50, 75, 100, 150, 200, 250, 300, 400, 500, 700, 1000, 2000, 4000, 8000];

/// The range leaves out a tenth of the passages it is drawn from. At any other length it may leave
/// out half as many again.
const OUTSIDE: f64 = 0.15;

struct Book {
    title: String,
    development: bool,
    /// The passages of each of `LENGTHS`.
    passages: Vec<Vec<Stylometry>>,
}

fn read(line: &str, novels: &Path, lex: &Lexicons) -> Book {
    let fields: Vec<&str> = line.split('\t').collect();
    let [number, title, split, _] = fields[..] else { panic!("four columns: {line}") };
    let text = std::fs::read_to_string(novels.join(format!("{number}.txt"))).expect("fiction.py fetched the novel");
    let doc = Document::mechanical(title, text, Format::Plain);
    let measured = |length: usize| {
        let runs = passages(&doc, length).into_iter().map(|run| measure_paragraphs(&doc, &doc.paragraphs[run], lex));
        // A run of whole paragraphs can miss a short length by far.
        let near = |words: usize| {
            if length < CHART_WINDOW { words.abs_diff(length) * 20 <= length * 3 } else { words >= length / 2 }
        };
        runs.filter(|style| near(style.words)).collect()
    };
    Book { title: title.to_owned(), development: split == "development", passages: LENGTHS.map(measured).into() }
}

/// What one occurrence adds to a measure that counts them, as a passage of this size reports it.
fn single(style: &Stylometry, measure: &str) -> f64 {
    match measure.split('/').nth(1) {
        Some("punctuation" | "markers" | "contractions") => 1000.0 / style.words as f64,
        Some("openings") => 1.0 / style.sentence_words.count as f64,
        _ => 0.0,
    }
}

struct Range {
    low: f64,
    median: f64,
    high: f64,
}

impl Range {
    /// Percentiles over the books' passages of `CHART_WINDOW` words, every book weighing the same.
    fn of<'a>(books: impl Iterator<Item = &'a Book>, measure: &str) -> Self {
        let window = LENGTHS.iter().position(|&length| length == CHART_WINDOW).expect("a tested length");
        let mut values: Vec<(f64, f64)> = books
            .map(|book| &book.passages[window])
            .flat_map(|run| run.iter().map(|style| (value(style, measure).expect("known"), 1.0 / run.len() as f64)))
            .collect();
        values.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let total: f64 = values.iter().map(|(_, weight)| weight).sum();
        let percentile = |share: f64| {
            let mut sum = 0.0;
            let reached = |(_, weight): &&(f64, f64)| {
                sum += weight;
                sum >= share * total
            };
            values.iter().find(reached).unwrap_or(&values[values.len() - 1]).0
        };
        Self { low: percentile(0.05), median: percentile(0.5), high: percentile(0.95) }
    }

    /// Mean over books of the share of passages outside the range, or too short for one occurrence
    /// to stay inside it.
    fn outside<'a>(&self, books: impl Iterator<Item = &'a Book>, length: usize, measure: &str) -> f64 {
        let shares: Vec<f64> = books
            .map(|book| &book.passages[length])
            .filter(|run| !run.is_empty())
            .map(|run| {
                let out = run.iter().filter(|style| {
                    let value = value(style, measure).expect("known");
                    value < self.low || value.max(single(style, measure)) > self.high
                });
                out.count() as f64 / run.len() as f64
            })
            .collect();
        shares.iter().sum::<f64>() / shares.len() as f64
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let novels = args.next().expect("the directory fiction.py filled");
    let write = args.next().is_some_and(|arg| arg == "--write");
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let list = std::fs::read_to_string(root.join("benchmarks/quality/fiction-books.tsv")).expect("the list of novels");
    let lex = Lexicons::default();
    let books: Vec<Book> = std::thread::scope(|scope| {
        let readers: Vec<_> = list
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| scope.spawn(|| read(line, Path::new(&novels), &lex)))
            .collect();
        readers.into_iter().map(|reader| reader.join().expect("the novel was read")).collect()
    });
    let window = LENGTHS.iter().position(|&length| length == CHART_WINDOW).expect("a tested length");
    let count: usize = books.iter().map(|book| book.passages[window].len()).sum();

    let mut data = format!(
        "// Generated by examples/typical_ranges.rs from {count} passages of {} novels. See typical-ranges.md.\n&[\n",
        books.len()
    );
    println!("| Measure | 5% | Median | 95% | Words needed | Outside, confirmation | Novel left out | Worst novel |");
    println!("| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |");
    for measure in MEASURES {
        let range = Range::of(books.iter(), measure);
        let split = |development| books.iter().filter(move |book| book.development == development);
        let first = (0..LENGTHS.len())
            .rev()
            .take_while(|&length| range.outside(split(true), length, measure) <= OUTSIDE)
            .last()
            .unwrap_or_else(|| panic!("{measure} drifts with length"));
        let left_out: Vec<(f64, &str)> = books
            .iter()
            .map(|book| {
                let others = Range::of(books.iter().filter(|other| other.title != book.title), measure);
                let out = book.passages[window].iter().filter(|style| {
                    let value = value(style, measure).expect("known");
                    value < others.low || value > others.high
                });
                (out.count() as f64 / book.passages[window].len() as f64, book.title.as_str())
            })
            .collect();
        let mean = left_out.iter().map(|(share, _)| share).sum::<f64>() / left_out.len() as f64;
        let most = left_out.iter().max_by(|a, b| a.0.total_cmp(&b.0)).expect("there are novels");
        let Range { low, median, high } = range;
        println!(
            "| `{measure}` | {low:.3} | {median:.3} | {high:.3} | {} | {:.0}% | {:.0}% | {:.0}%, {} |",
            LENGTHS[first],
            100.0 * range.outside(split(false), first, measure),
            100.0 * mean,
            100.0 * most.0,
            most.1,
        );
        writeln!(
            data,
            "    TypicalRange {{ measure: {measure:?}, low: {low:?}, median: {median:?}, high: {high:?}, min_words: {} }},",
            LENGTHS[first]
        )
        .expect("a string takes any text");
    }
    data.push_str("]\n");
    if write {
        std::fs::write(root.join("data/typical_ranges.rs"), data).expect("data/ is writable");
    }
}
