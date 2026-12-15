//! Measures of habit rather than of error: what an author does often enough that it does not
//! depend on the subject.

use foldhash::{HashMap, HashMapExt, HashSet, HashSetExt};
use schemars::JsonSchema;
use serde::Serialize;

use crate::document::{Document, Paragraph};
use crate::lexicon::Lexicons;
use crate::stats::{Summary, per_thousand};
use crate::text::normalize::PADS;

/// The type-token ratio at which MTLD counts a stretch of text as used up (McCarthy and Jarvis 2010).
const MTLD_THRESHOLD: f64 = 0.72;

/// HD-D's sample size (McCarthy and Jarvis 2007).
const HDD_DRAWS: usize = 42;

const MATTR_WINDOW: usize = 50;

/// Brunet's constant (Brunet 1978; Tweedie and Baayen 1998).
const BRUNET_A: f64 = 0.172;

#[derive(Debug, Clone, Copy, Default, Serialize, JsonSchema)]
pub struct Stylometry {
    pub words: usize,
    /// Mean letters per word.
    pub word_length: f64,
    /// Share of words longer than six letters.
    pub long_words: f64,
    pub sentence_words: Summary,
    /// Standard deviation of sentence length divided by its mean.
    pub sentence_variation: f64,
    pub paragraph_words: Summary,
    /// Share of words that are grammatical rather than descriptive.
    pub function_words: f64,
    /// Contracted words per 1,000 words.
    pub contractions: f64,
    /// Measure of textual lexical diversity: the mean number of words before vocabulary starts to repeat.
    pub mtld: f64,
    /// Yule's characteristic constant. Higher means a more repetitive vocabulary.
    pub yule_k: f64,
    /// HD-D: the expected share of different words in a random sample of 42 (McCarthy and Jarvis 2007).
    /// Unlike the share of words used once, it does not fall as the text grows.
    pub hdd: f64,
    /// Share of words inside quotation marks.
    pub dialogue: f64,
    /// Sentences mostly outside quotation marks.
    pub narration_voice: Voice,
    /// Sentences mostly inside quotation marks.
    pub dialogue_voice: Voice,
    pub openings: Openings,
    pub punctuation: Punctuation,
    pub vocabulary: Vocabulary,
    /// Share of words of each length in letters, from 1 to 15 or more: Mendenhall's characteristic curve.
    pub word_lengths: [f64; 15],
    pub characters: Characters,
    pub typography: Typography,
    pub markers: Markers,
}

/// Further measures of vocabulary, from the frequency of each word. Those marked as falling with
/// length can only compare texts of about the same size.
#[derive(Debug, Clone, Copy, Default, Serialize, JsonSchema)]
pub struct Vocabulary {
    /// Different words.
    pub types: usize,
    /// Type-token ratio. Falls with length.
    pub ttr: f64,
    /// Guiraud's root TTR: types over the square root of words. Falls with length, more slowly.
    pub root_ttr: f64,
    /// Carroll's corrected TTR: types over the square root of twice the words.
    pub corrected_ttr: f64,
    /// Herdan's C: log types over log words.
    pub log_ttr: f64,
    /// Moving-average TTR over windows of 50 words (Covington and McFall 2010).
    pub mattr: f64,
    /// Simpson's D: the chance that two words drawn at random are the same word.
    pub simpson_d: f64,
    /// Honoré's R: high when many words are used once. Infinite, reported as 0, when every word is.
    pub honore_r: f64,
    /// Sichel's S: share of the vocabulary used exactly twice.
    pub sichel_s: f64,
    /// Brunet's W, with a = 0.172. Lower is richer.
    pub brunet_w: f64,
    /// Share of the vocabulary used exactly once. Falls with length.
    pub hapax: f64,
    /// Share of the vocabulary used exactly twice.
    pub dis_legomena: f64,
    /// Shannon entropy of the word distribution, in bits per word.
    pub entropy: f64,
}

/// Shares of characters other than spaces.
#[derive(Debug, Clone, Copy, Default, Serialize, JsonSchema)]
pub struct Characters {
    pub letters: f64,
    pub uppercase: f64,
    pub digits: f64,
    pub punctuation: f64,
    /// Shannon entropy of the letters, case folded, in bits per letter.
    pub letter_entropy: f64,
}

/// Habits of typing, as shares of each pair of alternatives. Zero when neither is used.
#[derive(Debug, Clone, Copy, Default, Serialize, JsonSchema)]
pub struct Typography {
    /// Curly quotation marks and apostrophes among all of them.
    pub curly_quotes: f64,
    /// Em or en dashes among all dashes, counting `--` as a typed dash.
    pub dash_characters: f64,
    /// The single ellipsis character among all ellipses.
    pub ellipsis_character: f64,
    /// Sentences followed by two or more spaces, among sentences followed by a space.
    pub double_spaces: f64,
    /// Characters outside ASCII, per 1,000 characters.
    pub non_ascii: f64,
}

/// Words that mark stance and structure, per 1,000 words.
#[derive(Debug, Clone, Copy, Default, Serialize, JsonSchema)]
pub struct Markers {
    /// Can, could, may, might, must, shall, should, will, would, ought.
    pub modals: f64,
    /// However, therefore, moreover, furthermore, thus, nevertheless, and similar.
    pub connectives: f64,
}

/// The same habits measured on narration or on dialogue alone.
#[derive(Debug, Clone, Copy, Default, Serialize, JsonSchema)]
pub struct Voice {
    pub sentences: usize,
    /// Mean words per sentence.
    pub sentence_words: f64,
    /// Mean letters per word.
    pub word_length: f64,
    /// Contracted words per 1,000 words.
    pub contractions: f64,
}

/// Shares of sentences by the kind of word they begin with.
#[derive(Debug, Clone, Copy, Default, Serialize, JsonSchema)]
pub struct Openings {
    /// He, she, I, they, his, her, and the like.
    pub pronoun: f64,
    /// The, a, this, that.
    pub article: f64,
    /// And, but, or, so, yet, nor.
    pub conjunction: f64,
    /// A preposition or subordinating word that puts a phrase before the subject: when, after, in, as.
    pub fronted: f64,
    /// A word ending in -ing.
    pub ing: f64,
    /// An adverb ending in -ly.
    pub ly: f64,
    pub other: f64,
}

/// Marks per 1,000 words.
#[derive(Debug, Clone, Copy, Default, Serialize, JsonSchema)]
pub struct Punctuation {
    pub commas: f64,
    pub semicolons: f64,
    pub colons: f64,
    pub dashes: f64,
    pub ellipses: f64,
    pub questions: f64,
    pub exclamations: f64,
    pub parentheses: f64,
}

/// What the comparison counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Features {
    /// The most frequent words, names left out.
    Words,
    /// The most frequent three-character sequences, punctuation and spacing included.
    Characters,
    /// Both, averaged.
    #[default]
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Units {
    Files,
    Sections,
    /// Runs of paragraphs of about the same length, for a file without enough sections.
    Windows,
}

#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// Words compared; three times as many character sequences are.
    pub top: usize,
    /// Units shorter than this are left out.
    pub min_words: usize,
    /// Compare windows of this many words even when the file has sections.
    pub window: Option<usize>,
    pub features: Features,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Comparison {
    pub units: Units,
    pub features: Features,
    /// The standout a unit needs to be marked, which falls as the number of units grows.
    pub threshold: f64,
    /// Furthest from the others first. Empty when fewer than three units are long enough.
    pub distances: Vec<Distance>,
}

/// How far one text stands from the others in its group.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Distance {
    pub name: String,
    pub words: usize,
    /// First and last line, for sections and windows.
    pub lines: Option<[usize; 2]>,
    /// Mean Cosine Delta to each of the others (Smith and Aldridge 2011): one minus the cosine of
    /// the angle between their z-scored frequency profiles, from 0 for the same habits to 2.
    pub delta: f64,
    /// How many standard deviations this delta lies above the others' deltas.
    pub standout: f64,
    /// Whether `standout` reaches the comparison's threshold.
    pub stands_out: bool,
    /// The words whose rates differ most from the others'.
    pub habits: Vec<Habit>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Habit {
    pub word: String,
    /// Uses per 1,000 words here.
    pub here: f64,
    /// Mean uses per 1,000 words in the others.
    pub usual: f64,
}

pub fn measure(docs: &[Document], lex: &Lexicons) -> Stylometry {
    let parts: Vec<Part> = docs.iter().map(|doc| Part { doc, paragraphs: &doc.paragraphs }).collect();
    measure_parts(&parts, lex)
}

/// The measures of a run of the document's paragraphs, such as `&doc.paragraphs[3..4]` for one of
/// them. The work grows with the run, not with the document, and quotations opened in an earlier
/// paragraph still count.
pub fn measure_paragraphs(doc: &Document, paragraphs: &[Paragraph], lex: &Lexicons) -> Stylometry {
    measure_parts(&[Part { doc, paragraphs }], lex)
}

/// A run of paragraphs from one document.
#[derive(Clone, Copy)]
struct Part<'a> {
    doc: &'a Document,
    paragraphs: &'a [Paragraph],
}

fn paragraphs<'a>(parts: &'a [Part<'a>]) -> impl Iterator<Item = (&'a Document, &'a Paragraph)> + 'a {
    parts.iter().flat_map(|part| part.paragraphs.iter().map(move |p| (part.doc, p)))
}

fn sentences<'a>(parts: &'a [Part<'a>]) -> impl Iterator<Item = &'a crate::document::Sentence> + 'a {
    paragraphs(parts).flat_map(|(_, p)| &p.sentences)
}

fn measure_parts(parts: &[Part], lex: &Lexicons) -> Stylometry {
    let words: Vec<&str> = sentences(parts).flat_map(|s| &s.words).map(|w| w.lower.as_str()).collect();
    if words.is_empty() {
        return Stylometry::default();
    }
    let share = |count: usize, of: usize| if of == 0 { 0.0 } else { count as f64 / of as f64 };
    let counts = frequencies(words.iter().copied());
    let sentences: Vec<usize> = sentences(parts).map(|s| s.words.len()).filter(|&n| n > 0).collect();
    let paragraphs: Vec<usize> = paragraphs(parts).map(|(_, p)| p.word_count()).filter(|&n| n > 0).collect();
    let sentence_words = Summary::of(&sentences);
    let (voices, quoted) = voices(parts);
    Stylometry {
        words: words.len(),
        word_length: share(words.iter().map(|w| letters(w)).sum(), words.len()),
        long_words: share(words.iter().filter(|w| letters(w) > 6).count(), words.len()),
        sentence_words,
        sentence_variation: if sentence_words.mean > 0.0 { sentence_words.stdev / sentence_words.mean } else { 0.0 },
        paragraph_words: Summary::of(&paragraphs),
        function_words: share(words.iter().filter(|w| lex.stopwords.contains(w)).count(), words.len()),
        contractions: per_thousand(words.iter().filter(|w| contraction(w)).count(), words.len()),
        mtld: mtld(&words),
        yule_k: yule_k(&counts, words.len()),
        hdd: hdd(&counts, words.len()),
        dialogue: share(quoted, words.len()),
        narration_voice: voices[0].finish(),
        dialogue_voice: voices[1].finish(),
        openings: openings(parts, lex),
        punctuation: punctuation(parts, words.len()),
        vocabulary: vocabulary(&words, &counts),
        word_lengths: word_lengths(&words),
        characters: characters(parts),
        typography: typography(parts),
        markers: markers(&words),
    }
}

/// How often each distinct item occurs, rarest first: a fixed order, so that sums over it do not
/// change in their last digits from run to run.
fn frequencies<T: Eq + std::hash::Hash>(items: impl Iterator<Item = T>) -> Vec<usize> {
    let mut counts = HashMap::<T, usize>::new();
    for item in items {
        *counts.entry(item).or_default() += 1;
    }
    let mut counts: Vec<usize> = counts.into_values().collect();
    counts.sort_unstable();
    counts
}

fn vocabulary(words: &[&str], counts: &[usize]) -> Vocabulary {
    let n = words.len() as f64;
    let v = counts.len() as f64;
    let once = counts.iter().filter(|&&c| c == 1).count() as f64;
    let twice = counts.iter().filter(|&&c| c == 2).count() as f64;
    let pairs: f64 = counts.iter().map(|&c| (c * c.saturating_sub(1)) as f64).sum();
    Vocabulary {
        types: counts.len(),
        ttr: v / n,
        root_ttr: v / n.sqrt(),
        corrected_ttr: v / (2.0 * n).sqrt(),
        log_ttr: if n > 1.0 { v.ln() / n.ln() } else { 1.0 },
        mattr: crate::stats::mattr::mattr(words, MATTR_WINDOW),
        simpson_d: if n > 1.0 { pairs / (n * (n - 1.0)) } else { 0.0 },
        honore_r: if once < v { 100.0 * n.ln() / (1.0 - once / v) } else { 0.0 },
        sichel_s: twice / v,
        brunet_w: n.powf(v.powf(-BRUNET_A)),
        hapax: once / v,
        dis_legomena: twice / v,
        entropy: entropy(counts),
    }
}

/// Shannon entropy in bits of a distribution given by counts.
fn entropy(counts: &[usize]) -> f64 {
    if counts.is_empty() {
        return 0.0;
    }
    let total = counts.iter().sum::<usize>() as f64;
    -counts.iter().map(|&c| c as f64 / total).map(|p| p * p.log2()).sum::<f64>()
}

fn word_lengths(words: &[&str]) -> [f64; 15] {
    let mut tally = [0usize; 15];
    for word in words {
        tally[letters(word).clamp(1, 15) - 1] += 1;
    }
    tally.map(|n| n as f64 / words.len() as f64)
}

fn characters(parts: &[Part]) -> Characters {
    let [mut total, mut letters, mut upper, mut digits, mut marks] = [0usize; 5];
    for c in prose_chars(parts).filter(|c| !c.is_whitespace()) {
        total += 1;
        if c.is_alphabetic() {
            letters += 1;
            upper += usize::from(c.is_uppercase());
        } else if c.is_numeric() {
            digits += 1;
        } else {
            marks += 1;
        }
    }
    let share = |n: usize| if total == 0 { 0.0 } else { n as f64 / total as f64 };
    Characters {
        letters: share(letters),
        uppercase: share(upper),
        digits: share(digits),
        punctuation: share(marks),
        letter_entropy: entropy(&frequencies(
            prose_chars(parts).filter(|c| c.is_alphabetic()).flat_map(char::to_lowercase),
        )),
    }
}

fn prose_chars<'a>(parts: &'a [Part<'a>]) -> impl Iterator<Item = char> + 'a {
    paragraphs(parts)
        .map(|(doc, p)| p.span.slice(&doc.prose))
        .flat_map(|text| text.chars().chain(['\n']))
        .filter(|c| !PADS.contains(c))
}

fn typography(parts: &[Part]) -> Typography {
    let [mut curly, mut straight, mut dash_chars, mut typed_dashes, mut ellipsis_chars, mut dotted] = [0usize; 6];
    let [mut double, mut single, mut non_ascii, mut total] = [0usize; 4];
    let (mut previous, mut hyphens, mut dots, mut spaces) = (' ', 0, 0, 0);
    for c in prose_chars(parts) {
        total += 1;
        non_ascii += usize::from(!c.is_ascii());
        match c {
            '“' | '”' | '‘' | '’' => curly += 1,
            '"' | '\'' => straight += 1,
            '—' | '–' => dash_chars += 1,
            '…' => ellipsis_chars += 1,
            _ => {}
        }
        if c == '-' {
            hyphens += 1;
        } else {
            typed_dashes += usize::from(std::mem::take(&mut hyphens) >= 2);
        }
        if c == '.' {
            dots += 1;
        } else if c != ' ' || dots < 3 {
            dotted += usize::from(std::mem::take(&mut dots) >= 3);
        }
        if c == ' ' {
            spaces += 1;
        } else {
            if spaces > 0 && matches!(previous, '.' | '?' | '!') && c.is_uppercase() {
                if spaces >= 2 { double += 1 } else { single += 1 }
            }
            spaces = 0;
            previous = c;
        }
    }
    let share = |part: usize, other: usize| if part + other == 0 { 0.0 } else { part as f64 / (part + other) as f64 };
    Typography {
        curly_quotes: share(curly, straight),
        dash_characters: share(dash_chars, typed_dashes),
        ellipsis_character: share(ellipsis_chars, dotted),
        double_spaces: share(double, single),
        non_ascii: per_thousand(non_ascii, total),
    }
}

fn markers(words: &[&str]) -> Markers {
    const MODALS: [&str; 10] = ["can", "could", "may", "might", "must", "shall", "should", "will", "would", "ought"];
    const CONNECTIVES: [&str; 16] = [
        "however",
        "therefore",
        "moreover",
        "furthermore",
        "thus",
        "hence",
        "nevertheless",
        "nonetheless",
        "consequently",
        "meanwhile",
        "additionally",
        "accordingly",
        "besides",
        "otherwise",
        "instead",
        "indeed",
    ];
    let count = |list: &[&str]| words.iter().filter(|w| list.contains(w)).count();
    Markers {
        modals: per_thousand(count(&MODALS), words.len()),
        connectives: per_thousand(count(&CONNECTIVES), words.len()),
    }
}

fn letters(word: &str) -> usize {
    word.chars().filter(|c| c.is_alphabetic()).count()
}

#[derive(Default)]
struct VoiceTally {
    sentences: usize,
    words: usize,
    letters: usize,
    contractions: usize,
}

impl VoiceTally {
    fn finish(&self) -> Voice {
        let per_word = |n: usize| if self.words == 0 { 0.0 } else { n as f64 / self.words as f64 };
        Voice {
            sentences: self.sentences,
            sentence_words: if self.sentences == 0 { 0.0 } else { self.words as f64 / self.sentences as f64 },
            word_length: per_word(self.letters),
            contractions: per_thousand(self.contractions, self.words),
        }
    }
}

/// Narration and dialogue tallies, and the number of quoted words. A sentence counts as dialogue
/// when most of its words are quoted.
fn voices(parts: &[Part]) -> ([VoiceTally; 2], usize) {
    let mut tallies = [VoiceTally::default(), VoiceTally::default()];
    let mut quoted = 0;
    for (_, p) in paragraphs(parts) {
        for sentence in p.sentences.iter().filter(|s| !s.words.is_empty()) {
            let inside = sentence.words.iter().filter(|w| p.quoted_at(w.span.start)).count();
            quoted += inside;
            let tally = &mut tallies[usize::from(inside * 2 > sentence.words.len())];
            tally.sentences += 1;
            for word in &sentence.words {
                tally.words += 1;
                tally.letters += letters(&word.lower);
                tally.contractions += usize::from(contraction(&word.lower));
            }
        }
    }
    (tallies, quoted)
}

fn openings(parts: &[Part], lex: &Lexicons) -> Openings {
    let mut tally = [0usize; 7];
    for word in sentences(parts).filter_map(|s| s.words.first()) {
        let w = word.lower.as_str();
        let kind = match w {
            "i" | "you" | "he" | "she" | "it" | "we" | "they" | "my" | "your" | "his" | "her" | "its" | "our"
            | "their" | "one" => 0,
            "the" | "a" | "an" | "this" | "that" | "these" | "those" => 1,
            "and" | "but" | "or" | "so" | "yet" | "nor" => 2,
            "when" | "while" | "if" | "because" | "although" | "though" | "as" | "since" | "until" | "after"
            | "before" | "once" | "unless" | "whenever" | "in" | "on" | "at" | "with" | "from" | "by" | "for"
            | "through" | "into" | "during" | "under" | "over" | "without" | "upon" | "behind" | "beyond"
            | "across" | "along" | "among" | "around" | "toward" | "towards" | "against" | "despite" | "like"
            | "outside" | "inside" | "beneath" | "above" | "below" | "between" | "within" | "throughout" => 3,
            "nothing" | "something" | "anything" | "everything" | "morning" | "evening" | "king" | "thing"
            | "spring" | "nothing's" | "something's" | "everything's" => 6,
            _ if w.len() > 4 && w.ends_with("ing") => 4,
            _ if w.ends_with("ly") && !lex.not_adverbs.contains(w) => 5,
            _ => 6,
        };
        tally[kind] += 1;
    }
    let total = tally.iter().sum::<usize>().max(1) as f64;
    let [pronoun, article, conjunction, fronted, ing, ly, other] = tally.map(|n| n as f64 / total);
    Openings { pronoun, article, conjunction, fronted, ing, ly, other }
}

/// `'s` is left out after a name or noun, where it is nearly always a possessive.
fn contraction(word: &str) -> bool {
    const IS: [&str; 14] = [
        "he's",
        "here's",
        "how's",
        "it's",
        "let's",
        "she's",
        "that's",
        "there's",
        "what's",
        "when's",
        "where's",
        "who's",
        "why's",
        "everything's",
    ];
    word.starts_with('\'') && word.len() > 1
        || ["n't", "'re", "'ve", "'ll", "'d", "'m"].iter().any(|ending| word.ends_with(ending))
        || IS.contains(&word)
}

/// Yule's K, with frequencies given per word type.
fn yule_k(counts: &[usize], words: usize) -> f64 {
    let squares: f64 = counts.iter().map(|n| (n * n) as f64).sum();
    let n = words as f64;
    10_000.0 * (squares - n) / (n * n)
}

/// HD-D as a share of the sample: for each word type, the chance that a random sample of 42 words
/// without replacement contains it, summed and divided by 42. `counts` must be sorted.
fn hdd(counts: &[usize], words: usize) -> f64 {
    let draws = HDD_DRAWS.min(words);
    if draws == 0 {
        return 0.0;
    }
    let absent = |count: usize| {
        if words - count < draws {
            return 0.0;
        }
        (0..draws).map(|i| (words - count - i) as f64 / (words - i) as f64).product::<f64>()
    };
    counts.chunk_by(|a, b| a == b).map(|equal| equal.len() as f64 * (1.0 - absent(equal[0]))).sum::<f64>()
        / draws as f64
}

fn mtld(words: &[&str]) -> f64 {
    let forward = mtld_pass(words.iter().copied(), words.len());
    let backward = mtld_pass(words.iter().rev().copied(), words.len());
    (forward + backward) / 2.0
}

/// Words per completed stretch, where the last, unfinished stretch counts for the part of the way
/// its ratio has fallen.
fn mtld_pass<'a>(words: impl Iterator<Item = &'a str>, total: usize) -> f64 {
    let mut factors = 0.0;
    let mut seen = HashSet::new();
    let mut length = 0usize;
    for word in words {
        length += 1;
        seen.insert(word);
        if (seen.len() as f64) < MTLD_THRESHOLD * length as f64 {
            factors += 1.0;
            seen.clear();
            length = 0;
        }
    }
    if length > 0 {
        factors += (1.0 - seen.len() as f64 / length as f64) / (1.0 - MTLD_THRESHOLD);
    }
    if factors > 0.0 { total as f64 / factors } else { total as f64 }
}

fn punctuation(parts: &[Part], words: usize) -> Punctuation {
    let [mut commas, mut semicolons, mut colons, mut dashes, mut ellipses] = [0usize; 5];
    let [mut questions, mut exclamations, mut parentheses] = [0usize; 3];
    for (doc, p) in paragraphs(parts) {
        let (mut dots, mut hyphens) = (0, 0);
        for c in p.span.slice(&doc.prose).chars().filter(|c| !PADS.contains(c)).chain(['\n']) {
            match c {
                '.' => dots += 1,
                // ". . ." is an ellipsis too.
                ' ' if dots > 0 => {}
                _ => ellipses += usize::from(std::mem::take(&mut dots) > 2),
            }
            match c {
                '-' => hyphens += 1,
                _ => dashes += usize::from(std::mem::take(&mut hyphens) > 1),
            }
            match c {
                ',' => commas += 1,
                ';' => semicolons += 1,
                ':' => colons += 1,
                '—' | '–' | '―' => dashes += 1,
                '…' => ellipses += 1,
                '?' => questions += 1,
                '!' => exclamations += 1,
                '(' => parentheses += 1,
                _ => {}
            }
        }
    }
    let rate = |count| per_thousand(count, words);
    Punctuation {
        commas: rate(commas),
        semicolons: rate(semicolons),
        colons: rate(colons),
        dashes: rate(dashes),
        ellipses: rate(ellipses),
        questions: rate(questions),
        exclamations: rate(exclamations),
        parentheses: rate(parentheses),
    }
}

/// The chance, with every unit by one author in one manner, that any unit is marked, if
/// deltas were normally distributed. Real deltas have heavier tails: on passages from one novel,
/// marks came up in about one book in twenty (`benchmarks/quality/stylometry.py`).
const FALSE_MARKS: f64 = 0.02;

/// The standout beyond which a unit is marked among `units`: the upper bound of a prediction
/// interval for one more value drawn like the others, Bonferroni-corrected for testing each unit.
pub fn threshold(units: usize) -> f64 {
    if units < 3 {
        return f64::INFINITY;
    }
    let others = (units - 1) as f64;
    student_t_quantile(1.0 - FALSE_MARKS / units as f64, others - 1.0) * (1.0 + 1.0 / others).sqrt()
}

/// The number of character sequences compared for each word.
const GRAMS_PER_WORD: usize = 3;

type Gram = [char; 3];

struct Unit<'a> {
    name: String,
    lines: Option<[usize; 2]>,
    words: usize,
    counts: HashMap<&'a str, usize>,
    grams: HashMap<Gram, usize>,
}

/// Compares the files, or the sections or windows of a single file, by Cosine Delta.
pub fn compare(docs: &[Document], options: &Options) -> Comparison {
    let names = names(docs);
    let min_words = options.window.map_or(options.min_words, |size| options.min_words.min(size / 2)).max(1);
    let (kind, mut units) = match (docs, options.window) {
        ([doc], Some(size)) => (Units::Windows, windows(doc, size.max(1), &names)),
        ([doc], None) => {
            let sections = sections(doc, &names);
            if sections.iter().filter(|u| u.words >= min_words).count() >= 3 {
                (Units::Sections, sections)
            } else {
                (Units::Windows, windows(doc, min_words.max(DEFAULT_WINDOW), &names))
            }
        }
        _ => {
            (Units::Files, docs.iter().map(|doc| unit(doc, &doc.paragraphs, doc.name.clone(), None, &names)).collect())
        }
    };
    units.retain(|unit| unit.words >= min_words);
    let mut distances = Vec::new();
    let mut limit = f64::INFINITY;
    if units.len() >= 3 {
        let words = profile(&units, |u| &u.counts, options.top);
        let grams = profile(&units, |u| &u.grams, options.top * GRAMS_PER_WORD);
        let deltas: Vec<f64> = match options.features {
            Features::Words => words.deltas(),
            Features::Characters => grams.deltas(),
            Features::Both => words.deltas().iter().zip(grams.deltas()).map(|(a, b)| (a + b) / 2.0).collect(),
        };
        let standouts = standouts(&deltas);
        let threshold = threshold(units.len());
        distances = units
            .iter()
            .enumerate()
            .map(|(i, unit)| Distance {
                name: unit.name.clone(),
                words: unit.words,
                lines: unit.lines,
                delta: deltas[i],
                standout: standouts[i],
                stands_out: standouts[i] >= threshold,
                habits: words.habits(i),
            })
            .collect();
        distances.sort_by(|a, b| b.delta.total_cmp(&a.delta));
        limit = threshold;
    }
    Comparison { units: kind, features: options.features, threshold: limit, distances }
}

/// Words per window when a file has too few sections and none was asked for.
pub const DEFAULT_WINDOW: usize = 3000;

struct Profile<K> {
    keys: Vec<K>,
    /// Rate per 1,000 of each key, by unit.
    rates: Vec<Vec<f64>>,
}

/// The `top` features with the highest mean rate across units, weighting each unit equally.
fn profile<'u, K: Copy + Ord + std::hash::Hash + 'u>(
    units: &'u [Unit<'_>],
    counts: impl Fn(&'u Unit<'_>) -> &'u HashMap<K, usize>,
    top: usize,
) -> Profile<K> {
    let totals: Vec<usize> = units.iter().map(|u| counts(u).values().sum::<usize>().max(1)).collect();
    let mut mean = HashMap::<K, f64>::new();
    for (unit, total) in units.iter().zip(&totals) {
        for (&key, &n) in counts(unit) {
            *mean.entry(key).or_default() += n as f64 / *total as f64;
        }
    }
    let mut keys: Vec<(K, f64)> = mean.into_iter().collect();
    keys.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    keys.truncate(top);
    let keys: Vec<K> = keys.into_iter().map(|(key, _)| key).collect();
    let rates = units
        .iter()
        .zip(&totals)
        .map(|(unit, &total)| {
            keys.iter().map(|key| per_thousand(counts(unit).get(key).copied().unwrap_or(0), total)).collect()
        })
        .collect();
    Profile { keys, rates }
}

impl<K: Copy> Profile<K> {
    /// Each unit's rates as z-scores against all units; keys that never vary are left out.
    fn z_scores(&self) -> Vec<Vec<f64>> {
        let n = self.rates.len() as f64;
        let mut z = vec![Vec::with_capacity(self.keys.len()); self.rates.len()];
        for k in 0..self.keys.len() {
            let mean = self.rates.iter().map(|r| r[k]).sum::<f64>() / n;
            let deviation = (self.rates.iter().map(|r| (r[k] - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt();
            if deviation > 0.0 {
                for (row, rates) in z.iter_mut().zip(&self.rates) {
                    row.push((rates[k] - mean) / deviation);
                }
            }
        }
        z
    }

    /// Mean Cosine Delta from each unit to every other.
    fn deltas(&self) -> Vec<f64> {
        let z = self.z_scores();
        let norms: Vec<f64> = z.iter().map(|row| row.iter().map(|v| v * v).sum::<f64>().sqrt()).collect();
        let n = z.len();
        let mut sums = vec![0.0; n];
        for i in 0..n {
            for j in i + 1..n {
                let dot: f64 = z[i].iter().zip(&z[j]).map(|(a, b)| a * b).sum();
                let cosine = if norms[i] > 0.0 && norms[j] > 0.0 { dot / (norms[i] * norms[j]) } else { 0.0 };
                sums[i] += 1.0 - cosine;
                sums[j] += 1.0 - cosine;
            }
        }
        sums.into_iter().map(|sum| sum / (n - 1) as f64).collect()
    }
}

impl Profile<&str> {
    fn habits(&self, unit: usize) -> Vec<Habit> {
        let others = (self.rates.len() - 1) as f64;
        let mut scored: Vec<(f64, Habit)> = self
            .keys
            .iter()
            .enumerate()
            .filter_map(|(k, word)| {
                let rates = self.rates.iter().map(|r| r[k]);
                let mean = rates.clone().sum::<f64>() / (others + 1.0);
                let deviation = (rates.map(|r| (r - mean).powi(2)).sum::<f64>() / others).sqrt();
                let here = self.rates[unit][k];
                let usual = (mean * (others + 1.0) - here) / others;
                (deviation > 0.0)
                    .then(|| ((here - mean).abs() / deviation, Habit { word: word.to_string(), here, usual }))
            })
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        scored.into_iter().take(5).map(|(_, habit)| habit).collect()
    }
}

/// Each value's distance above the mean of the others, in the others' standard deviations.
fn standouts(values: &[f64]) -> Vec<f64> {
    let n = values.len();
    if n < 3 {
        return vec![0.0; n];
    }
    let total: f64 = values.iter().sum();
    let squares: f64 = values.iter().map(|v| v * v).sum();
    values
        .iter()
        .map(|&v| {
            let others = (n - 1) as f64;
            let mean = (total - v) / others;
            let variance = ((squares - v * v) - others * mean * mean) / (others - 1.0);
            if variance > f64::EPSILON { (v - mean) / variance.sqrt() } else { 0.0 }
        })
        .collect()
}

/// The `p` quantile of Student's t with `df` degrees of freedom, for `p` above one half.
fn student_t_quantile(p: f64, df: f64) -> f64 {
    let upper = |t: f64| 0.5 * incomplete_beta(df / (df + t * t), df / 2.0, 0.5);
    let (mut low, mut high) = (0.0, 1.0);
    while upper(high) > 1.0 - p {
        high *= 2.0;
    }
    for _ in 0..200 {
        let mid = (low + high) / 2.0;
        if upper(mid) > 1.0 - p { low = mid } else { high = mid }
    }
    (low + high) / 2.0
}

/// The regularized incomplete beta function, by its continued fraction (Numerical Recipes 6.4).
fn incomplete_beta(x: f64, a: f64, b: f64) -> f64 {
    if x <= 0.0 || x >= 1.0 {
        return x.clamp(0.0, 1.0);
    }
    let front = (ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * (1.0 - x).ln()).exp();
    if x < (a + 1.0) / (a + b + 2.0) {
        front * beta_fraction(x, a, b) / a
    } else {
        1.0 - front * beta_fraction(1.0 - x, b, a) / b
    }
}

fn beta_fraction(x: f64, a: f64, b: f64) -> f64 {
    const TINY: f64 = 1e-300;
    let mut c = 1.0;
    let mut d = 1.0 - (a + b) * x / (a + 1.0);
    d = 1.0 / if d.abs() < TINY { TINY } else { d };
    let mut h = d;
    for m in 1..300 {
        let m = f64::from(m);
        for numerator in [
            m * (b - m) * x / ((a + 2.0 * m - 1.0) * (a + 2.0 * m)),
            -(a + m) * (a + b + m) * x / ((a + 2.0 * m) * (a + 2.0 * m + 1.0)),
        ] {
            d = 1.0 + numerator * d;
            d = 1.0 / if d.abs() < TINY { TINY } else { d };
            c = 1.0 + numerator / c;
            c = if c.abs() < TINY { TINY } else { c };
            h *= d * c;
        }
        if (d * c - 1.0).abs() < 1e-15 {
            break;
        }
    }
    h
}

/// Lanczos approximation (g = 7, n = 9).
fn ln_gamma(x: f64) -> f64 {
    const G: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    if x < 0.5 {
        return std::f64::consts::PI.ln() - (std::f64::consts::PI * x).sin().ln() - ln_gamma(1.0 - x);
    }
    let x = x - 1.0;
    let t = x + 7.5;
    let sum = G[1..].iter().enumerate().fold(G[0], |sum, (i, g)| sum + g / (x + i as f64 + 1.0));
    0.5 * (2.0 * std::f64::consts::PI).ln() + (x + 0.5) * t.ln() - t + sum.ln()
}

fn unit<'a>(
    doc: &'a Document,
    paragraphs: &'a [Paragraph],
    name: String,
    lines: Option<[usize; 2]>,
    names: &HashSet<&str>,
) -> Unit<'a> {
    let mut unit = Unit { name, lines, words: 0, counts: HashMap::new(), grams: HashMap::new() };
    let mut text = String::new();
    for p in paragraphs {
        let mut at = p.span.start;
        for word in p.sentences.iter().flat_map(|s| &s.words) {
            unit.words += 1;
            let lower = word.lower.as_str();
            let named = names.contains(lower);
            if !named {
                *unit.counts.entry(lower).or_default() += 1;
            }
            gap(&doc.prose[at..word.span.start], &mut text);
            text.push_str(if named { "#" } else { lower });
            at = word.span.end;
        }
        gap(&doc.prose[at..p.span.end], &mut text);
        text.push(' ');
    }
    let chars: Vec<char> = text.chars().collect();
    for gram in chars.windows(3) {
        *unit.grams.entry([gram[0], gram[1], gram[2]]).or_default() += 1;
    }
    unit
}

/// The marks between two words, lower-cased, with any run of spacing as one space.
fn gap(between: &str, text: &mut String) {
    for c in between.chars().filter(|c| !PADS.contains(c)) {
        if c.is_whitespace() {
            if !text.ends_with(' ') {
                text.push(' ');
            }
        } else {
            text.extend(c.to_lowercase());
        }
    }
}

fn lines(doc: &Document, paragraphs: &[Paragraph]) -> Option<[usize; 2]> {
    let (first, last) = (paragraphs.first()?, paragraphs.last()?);
    Some([doc.position(first.span.start).line, doc.position(last.span.end).line])
}

fn sections<'a>(doc: &'a Document, names: &HashSet<&str>) -> Vec<Unit<'a>> {
    doc.sections()
        .map(|(section, run)| unit(doc, run, doc.section_title(section).to_string(), lines(doc, run), names))
        .collect()
}

fn windows<'a>(doc: &'a Document, size: usize, names: &HashSet<&str>) -> Vec<Unit<'a>> {
    passages(doc, size)
        .into_iter()
        .map(|range| {
            let run = &doc.paragraphs[range];
            let lines = lines(doc, run);
            let name = lines.map_or_else(String::new, |[a, b]| format!("lines {a}-{b}"));
            unit(doc, run, name, lines, names)
        })
        .collect()
}

/// Runs of whole paragraphs, as many as fit `size` words each, of about equal length.
pub fn passages(doc: &Document, size: usize) -> Vec<std::ops::Range<usize>> {
    let total: usize = doc.paragraphs.iter().map(Paragraph::word_count).sum();
    let count = (total as f64 / size as f64).round().max(1.0) as usize;
    let mut bounds = Vec::with_capacity(count);
    let (mut start, mut words) = (0, 0);
    for (i, p) in doc.paragraphs.iter().enumerate() {
        words += p.word_count();
        if words * count >= total * (bounds.len() + 1) {
            bounds.push(start..i + 1);
            start = i + 1;
        }
    }
    if start < doc.paragraphs.len() {
        bounds.push(start..doc.paragraphs.len());
    }
    bounds
}

/// One measure of the chart, with the mean and standard deviation of the reference stories.
#[derive(Debug, Clone, Copy, Serialize, JsonSchema)]
pub struct StyleAxis {
    /// The measure's path in the stylometry output, such as `/long_words`.
    pub measure: &'static str,
    pub mean: f64,
    pub deviation: f64,
}

/// Where human and AI-written stories lie on a pair of measures. Each density is sampled on a
/// square grid, row by row from `low` to `high`, over the measures' standardized values: the
/// first measure across, the second up.
#[derive(Debug, Clone, Copy, Serialize, JsonSchema)]
pub struct StylePair {
    /// Indices into `StyleReference::measures`.
    pub axes: [usize; 2],
    pub low: [f64; 2],
    pub high: [f64; 2],
    pub human: &'static [f32],
    pub ai: &'static [f32],
    /// Densities above which half, and nine tenths, of the human stories lie.
    pub human_levels: [f64; 2],
    /// The same for the AI-written stories.
    pub ai_levels: [f64; 2],
    /// The chance that a held-out ChatGPT story lies nearer the AI area than a held-out human story.
    pub auc: f64,
    /// The same for Claude stories, which the areas were not fitted on: a guide to other models.
    pub auc_unseen: f64,
    /// Share of 500-word passages from 24 published novels that lie nearer the AI area.
    pub novels_closer: f64,
    /// The highest share in any one of those novels.
    pub novels_closer_most: f64,
}

/// The reference areas of every pair of chart measures. The stories are the WritingPrompts part of
/// the Ghostbuster data (Verma et al. 2024, CC BY 3.0): stories posted to r/WritingPrompts and
/// stories ChatGPT wrote to the same prompts in 2023.
#[derive(Debug, Clone, Copy, Serialize, JsonSchema)]
pub struct StyleReference {
    pub measures: &'static [StyleAxis],
    pub pairs: &'static [StylePair],
    /// The pair that best separated the fitted stories under cross-validation, shown first.
    pub default: usize,
    pub novel_windows: usize,
    /// Human and ChatGPT stories fitted, then human, ChatGPT, and Claude stories held out.
    pub stories: [usize; 5],
}

pub static REFERENCE: StyleReference = include!("../../data/style_reference.rs");

/// Words per passage, near the length of the reference stories.
pub const CHART_WINDOW: usize = 500;

impl StylePair {
    pub fn size(&self) -> usize {
        (self.human.len() as f64).sqrt().round() as usize
    }

    /// Bilinear interpolation of a density at standardized coordinates, clamped to the grid.
    fn density(&self, grid: &[f32], at: [f64; 2]) -> f64 {
        let size = self.size();
        let cell = |axis: usize| {
            let step = (self.high[axis] - self.low[axis]) / (size - 1) as f64;
            let position = ((at[axis] - self.low[axis]) / step).clamp(0.0, (size - 1) as f64 - 1e-9);
            (position as usize, position.fract())
        };
        let ((x, fx), (y, fy)) = (cell(0), cell(1));
        let value = |x: usize, y: usize| f64::from(grid[y * size + x]);
        value(x, y) * (1.0 - fx) * (1.0 - fy)
            + value(x + 1, y) * fx * (1.0 - fy)
            + value(x, y + 1) * (1.0 - fx) * fy
            + value(x + 1, y + 1) * fx * fy
    }

    /// Where a passage lies, given its standardized values on this pair's two measures.
    pub fn nearer(&self, at: [f64; 2]) -> Nearer {
        let (human, ai) = (self.density(self.human, at), self.density(self.ai, at));
        if human < self.human_levels[1] && ai < self.ai_levels[1] {
            Nearer::Neither
        } else if ai > human {
            Nearer::Ai
        } else {
            Nearer::Human
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Nearer {
    Human,
    Ai,
    /// Outside the area of nine tenths of either kind of story.
    Neither,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct StyleChart {
    pub reference: &'static StyleReference,
    pub points: Vec<ChartPoint>,
}

/// One passage of about 500 words.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ChartPoint {
    pub file: String,
    pub lines: Option<[usize; 2]>,
    pub words: usize,
    /// Each chart measure in its own units, in the order of `StyleReference::measures`.
    pub values: Vec<f64>,
    /// The same, standardized against the reference stories, for plotting.
    pub at: Vec<f64>,
    /// Where the passage lies on each pair, in the order of `StyleReference::pairs`.
    pub nearer: Vec<Nearer>,
}

/// Places each passage of about 500 words on the reference chart. Passages under half that are
/// left out, since the measures of a few sentences say little.
pub fn chart(docs: &[Document], lex: &Lexicons) -> StyleChart {
    let reference = &REFERENCE;
    let mut points = Vec::new();
    for doc in docs {
        for range in passages(doc, CHART_WINDOW) {
            let run = &doc.paragraphs[range];
            let style = measure_parts(&[Part { doc, paragraphs: run }], lex);
            if style.words < CHART_WINDOW / 2 {
                continue;
            }
            let values: Vec<f64> =
                reference.measures.iter().map(|axis| value(&style, axis.measure).unwrap_or(f64::NAN)).collect();
            let at: Vec<f64> =
                reference.measures.iter().zip(&values).map(|(axis, v)| (v - axis.mean) / axis.deviation).collect();
            let nearer = reference.pairs.iter().map(|pair| pair.nearer(pair.axes.map(|i| at[i]))).collect();
            points.push(ChartPoint {
                file: doc.name.clone(),
                lines: lines(doc, run),
                words: style.words,
                values,
                at,
                nearer,
            });
        }
    }
    StyleChart { reference, points }
}

/// A measure by its path in the output, for the measures that the chart or [`TYPICAL`] may use.
pub fn value(style: &Stylometry, measure: &str) -> Option<f64> {
    let (p, o, m) = (&style.punctuation, &style.openings, &style.markers);
    Some(match measure {
        "/mtld" => style.mtld,
        "/hdd" => style.hdd,
        "/yule_k" => style.yule_k,
        "/vocabulary/mattr" => style.vocabulary.mattr,
        "/vocabulary/simpson_d" => style.vocabulary.simpson_d,
        "/sentence_variation" => style.sentence_variation,
        "/sentence_words/mean" => style.sentence_words.mean,
        "/function_words" => style.function_words,
        "/contractions" => style.contractions,
        "/word_length" => style.word_length,
        "/long_words" => style.long_words,
        "/dialogue" => style.dialogue,
        "/punctuation/commas" => p.commas,
        "/punctuation/semicolons" => p.semicolons,
        "/punctuation/colons" => p.colons,
        "/punctuation/dashes" => p.dashes,
        "/punctuation/ellipses" => p.ellipses,
        "/punctuation/questions" => p.questions,
        "/punctuation/exclamations" => p.exclamations,
        "/punctuation/parentheses" => p.parentheses,
        "/openings/pronoun" => o.pronoun,
        "/openings/article" => o.article,
        "/openings/conjunction" => o.conjunction,
        "/openings/fronted" => o.fronted,
        "/openings/ing" => o.ing,
        "/openings/ly" => o.ly,
        "/markers/modals" => m.modals,
        "/markers/connectives" => m.connectives,
        "/characters/letter_entropy" => style.characters.letter_entropy,
        _ => return None,
    })
}

/// Where a measure falls in published fiction, and how long a text must be before that says
/// anything. Nine passages in ten lie from `low` to `high`, but one author can lie outside for most
/// of a book, so a text outside is unusual rather than wrong.
#[derive(Debug, Clone, Copy, Serialize, JsonSchema)]
pub struct TypicalRange {
    /// The measure's path in the stylometry output, as [`value`] takes it.
    pub measure: &'static str,
    /// The 5th percentile. At zero, only `high` can tell a text apart.
    pub low: f64,
    pub median: f64,
    /// The 95th percentile.
    pub high: f64,
    /// Shorter texts leave the range too often by chance.
    pub min_words: usize,
}

/// Ranges over 500-word passages of 24 novels first published from 1813 to 1926, each novel weighing
/// the same. `docs/src/quality.md` gives the method. Measures that rise or fall with length,
/// such as the type-token ratio, have no range.
pub static TYPICAL: &[TypicalRange] = include!("../../data/typical_ranges.rs");

/// Where a text lies against a [`TypicalRange`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Below,
    Within,
    Above,
}

impl TypicalRange {
    /// `None` for a text too short to compare.
    pub fn place(&self, style: &Stylometry) -> Option<Place> {
        let value = value(style, self.measure).filter(|_| style.words >= self.min_words)?;
        Some(if value < self.low {
            Place::Below
        } else if value > self.high {
            Place::Above
        } else {
            Place::Within
        })
    }
}

#[cfg(feature = "graph")]
fn names(docs: &[Document]) -> HashSet<&str> {
    docs.iter().flat_map(|doc| &doc.names).map(String::as_str).collect()
}

#[cfg(not(feature = "graph"))]
fn names(_: &[Document]) -> HashSet<&str> {
    HashSet::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    fn doc(name: &str, text: &str) -> Document {
        Document::parse(name, text, Format::Markdown)
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} != {b}");
    }

    #[test]
    fn richness_follows_the_published_formulas() {
        // Three types with counts 2, 1, 1 in four words: 10,000 * (6 - 4) / 16.
        close(yule_k(&[1, 1, 2], 4), 1250.0);
        // The ratio first falls below 0.72 at the sixth word; the rest is one whole word of no repeats.
        let words = ["of", "the", "people", "by", "the", "people", "for"];
        close(mtld_pass(words.iter().copied(), words.len()), 7.0);
        close(mtld(&["a", "b", "c"]), 3.0);
        // lexicalrichness 0.5.1, hdd(draws=42), on the same counts.
        let counts: Vec<_> = [1; 10].into_iter().chain([10, 30, 50]).collect();
        close(hdd(&counts, 100), 0.171_356_800_959_160_45);
    }

    #[test]
    fn marks_and_contractions_are_counted_once_each() {
        let text =
            "Wait... it's late; don't go -- not yet! Mara's dog (the old one) ran. . . home: why? Well-known—yes…";
        let found = measure(&[doc("a", text)], &Lexicons::shared());
        let per = |n: usize| per_thousand(n, found.words);
        close(found.contractions, per(2));
        let marks = found.punctuation;
        close(marks.ellipses, per(3));
        close(marks.dashes, per(2));
        for one in [marks.semicolons, marks.colons, marks.questions, marks.exclamations, marks.parentheses] {
            close(one, per(1));
        }
        close(marks.commas, 0.0);
    }

    #[test]
    fn the_section_with_other_habits_stands_out() {
        let plain = "The man walked to the shore and the sea was cold and the wind was high. ".repeat(20);
        let varied = "The man went to the shore and the sea was grey and the wind was low. ".repeat(20);
        let other = "I think you know what I want, but you never tell me why you want it! ".repeat(20);
        let mut book = String::new();
        for (i, text) in [&plain, &varied, &plain, &other, &varied, &plain].iter().enumerate() {
            book += &format!("# {i}\n\n{text}\n\n");
        }
        let options = Options { top: 50, min_words: 100, window: None, features: Features::Both };
        let found = compare(&[doc("book.md", &book)], &options);
        assert_eq!(found.units, Units::Sections);
        assert_eq!(found.distances.len(), 6);
        assert_eq!(found.distances[0].name, "3");
        assert!(found.distances[0].stands_out && !found.distances[1].stands_out);
        let habits = &found.distances[0].habits;
        assert!(!habits.is_empty() && habits.iter().all(|h| h.here == 0.0 || h.usual == 0.0));
        assert!(compare(&[doc("a", &plain), doc("b", &other)], &options).distances.is_empty());
    }

    #[test]
    fn a_file_without_sections_is_read_in_windows() {
        let text = "The sea was cold. The wind was high and the man walked on.\n\n".repeat(800);
        let options = Options { top: 50, min_words: 500, window: None, features: Features::Words };
        let found = compare(&[doc("a.txt", &text)], &options);
        assert_eq!(found.units, Units::Windows);
        let total: usize = found.distances.iter().map(|d| d.words).sum();
        assert_eq!((found.distances.len(), total), (3, 10_400));
        assert!(found.distances.iter().all(|d| d.words.abs_diff(10_400 / 3) <= 13 && d.lines.is_some()));
    }

    #[test]
    fn vocabulary_follows_the_published_formulas() {
        let mut words = vec!["alpha"; 50];
        words.extend(["beta"; 30]);
        words.extend(["gamma"; 10]);
        words.extend(["d", "e", "f", "g", "h", "i", "j", "k", "l", "m"]);
        let counts = frequencies(words.iter());
        assert_eq!(counts, [[1; 10].as_slice(), &[10, 30, 50]].concat());
        let v = vocabulary(&words, &counts);
        // lexicalrichness 0.5.1 on the same words: rttr, cttr, Herdan, simpsond, mattr(window_size=50).
        close(v.root_ttr, 1.3);
        close(v.corrected_ttr, 0.919_238_815_542_511_7);
        close(v.log_ttr, 0.556_971_676_153_418_4);
        close(v.simpson_d, 0.344_444_444_444_444_44);
        close(v.mattr, 0.068_627_450_980_392_16);
        // By hand: 100 ln 100 / (1 - 10/13), 100^(13^-0.172), no word used twice.
        close(v.honore_r, 1_995.573_747_261_506_7);
        close(v.brunet_w, 19.344_834_528_527_503);
        close(v.sichel_s, 0.0);
        let p = [50.0, 30.0, 10.0].map(|n: f64| n / 100.0);
        close(v.entropy, -p.iter().map(|p| p * p.log2()).sum::<f64>() + 10.0 * 0.01 * 100f64.log2());
    }

    #[test]
    fn the_chart_reference_is_whole_and_places_its_peaks() {
        let r = &REFERENCE;
        let style = Stylometry::default();
        assert!(r.measures.iter().all(|axis| value(&style, axis.measure).is_some() && axis.deviation > 0.0));
        let n = r.measures.len();
        assert_eq!(r.pairs.len(), n * (n - 1) / 2);
        assert!(r.default < r.pairs.len() && r.novel_windows > 0);
        for pair in r.pairs {
            let size = pair.size();
            assert!(pair.axes[0] < pair.axes[1] && pair.axes[1] < n);
            assert_eq!((pair.human.len(), pair.ai.len()), (size * size, size * size));
            assert!(pair.auc > 0.5 && pair.auc_unseen > 0.5 && pair.novels_closer_most >= pair.novels_closer);
            let peak = |grid: &[f32]| {
                let i = (0..grid.len()).max_by(|&a, &b| grid[a].total_cmp(&grid[b])).unwrap();
                let step = |axis: usize| (pair.high[axis] - pair.low[axis]) / (size - 1) as f64;
                [pair.low[0] + (i % size) as f64 * step(0), pair.low[1] + (i / size) as f64 * step(1)]
            };
            assert_eq!(pair.nearer(peak(pair.human)), Nearer::Human);
            assert_eq!(pair.nearer(peak(pair.ai)), Nearer::Ai);
            assert_eq!(pair.nearer([40.0, -40.0]), Nearer::Neither);
        }
    }

    #[test]
    fn the_chart_places_each_passage_once() {
        let text = "The man walked to the shore. It was cold, and the long wind was rising again.\n\n".repeat(80);
        let found = chart(&[doc("a.txt", &text)], &Lexicons::shared());
        assert_eq!(found.points.iter().map(|p| p.words).sum::<usize>(), 1_280);
        assert_eq!(found.points.len(), 3);
        for point in &found.points {
            assert_eq!((point.at.len(), point.nearer.len()), (REFERENCE.measures.len(), REFERENCE.pairs.len()));
            assert!(point.at.iter().all(|v| v.is_finite()));
        }
    }

    #[test]
    fn thresholds_follow_student_t() {
        // R: qt(0.975, 10), qt(0.995, 1), qt(0.975, 2).
        assert!((student_t_quantile(0.975, 10.0) - 2.228_139).abs() < 1e-5);
        assert!((student_t_quantile(0.995, 1.0) - 63.656_74).abs() < 1e-3);
        assert!((student_t_quantile(0.975, 2.0) - 4.302_653).abs() < 1e-5);
        assert!(threshold(2).is_infinite());
        // SciPy: t.ppf(1 - 0.02 / n, n - 2) * sqrt(1 + 1 / (n - 1)).
        assert!((threshold(12) - 3.997_5).abs() < 1e-3 && (threshold(6) - 5.659_9).abs() < 1e-3);
    }

    #[test]
    fn narration_dialogue_and_openings_are_told_apart() {
        let text = "He ran. \"We can't stay,\" she said. The door shut. And then quiet. When it ended, we slept. \
                    Slowly the light came. Running hurt. Mara laughed.";
        let found = measure(&[doc("a", text)], &Lexicons::shared());
        assert_eq!((found.narration_voice.sentences, found.dialogue_voice.sentences), (7, 1));
        close(found.dialogue_voice.contractions, per_thousand(1, 5));
        close(found.dialogue, 3.0 / found.words as f64);
        let o = found.openings;
        close(o.pronoun, 2.0 / 8.0);
        for share in [o.article, o.conjunction, o.fronted, o.ing, o.ly, o.other] {
            close(share, 1.0 / 8.0);
        }
    }

    #[test]
    fn standouts_compare_each_value_with_the_rest() {
        let found = standouts(&[1.0, 2.0, 3.0, 10.0]);
        close(found[3], 8.0);
        close(found[0], (1.0 - 5.0) / 19f64.sqrt());
    }

    #[test]
    fn measuring_every_paragraph_measures_the_document() {
        let text = "“Come in,” she said, “and sit--\n\n“You’re late.” It wasn't so... He sat.\n\nRain fell; it fell.\n";
        let (doc, lex) = (Document::mechanical("t", text, crate::Format::Plain), Lexicons::default());
        let json = |style| serde_json::to_value::<Stylometry>(style).unwrap();
        let whole = json(measure_paragraphs(&doc, &doc.paragraphs, &lex));
        assert_eq!(whole, json(measure(std::slice::from_ref(&doc), &lex)));
        assert_ne!(whole, json(measure_paragraphs(&doc, &doc.paragraphs[1..2], &lex)));
    }

    #[test]
    fn a_text_is_placed_only_when_it_is_long_enough() {
        let mut style = Stylometry::default();
        for range in TYPICAL {
            assert!(range.low <= range.median && range.median <= range.high, "{range:?}");
            style.words = range.min_words - 1;
            assert_eq!(range.place(&style), None, "{range:?}");
            style.words = range.min_words;
            let expected = if range.low > 0.0 { Place::Below } else { Place::Within };
            assert_eq!(range.place(&style), Some(expected), "{range:?}");
        }
    }
}
