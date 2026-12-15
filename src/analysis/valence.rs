//! Sentence valence from the VADER lexicon and rules (Hutto and Gilbert 2014), adapted for
//! fiction as `data/valence.md` describes.

use std::collections::HashMap;
use std::sync::OnceLock;

const B_INCR: f64 = 0.293;
const B_DECR: f64 = -0.293;
const C_INCR: f64 = 0.733;
const N_SCALAR: f64 = -0.74;

const NEGATE: &[&str] = &[
    "aint",
    "arent",
    "cannot",
    "cant",
    "couldnt",
    "darent",
    "didnt",
    "doesnt",
    "ain't",
    "aren't",
    "can't",
    "couldn't",
    "daren't",
    "didn't",
    "doesn't",
    "dont",
    "hadnt",
    "hasnt",
    "havent",
    "isnt",
    "mightnt",
    "mustnt",
    "neither",
    "don't",
    "hadn't",
    "hasn't",
    "haven't",
    "isn't",
    "mightn't",
    "mustn't",
    "neednt",
    "needn't",
    "never",
    "none",
    "nope",
    "nor",
    "not",
    "nothing",
    "nowhere",
    "oughtnt",
    "shant",
    "shouldnt",
    "uhuh",
    "wasnt",
    "werent",
    "oughtn't",
    "shan't",
    "shouldn't",
    "uh-uh",
    "wasn't",
    "weren't",
    "without",
    "wont",
    "wouldnt",
    "won't",
    "wouldn't",
    "rarely",
    "seldom",
    "despite",
];

const BOOSTERS: &[(&str, f64)] = &[
    ("absolutely", B_INCR),
    ("amazingly", B_INCR),
    ("awfully", B_INCR),
    ("completely", B_INCR),
    ("considerable", B_INCR),
    ("considerably", B_INCR),
    ("decidedly", B_INCR),
    ("deeply", B_INCR),
    ("effing", B_INCR),
    ("enormous", B_INCR),
    ("enormously", B_INCR),
    ("entirely", B_INCR),
    ("especially", B_INCR),
    ("exceptional", B_INCR),
    ("exceptionally", B_INCR),
    ("extreme", B_INCR),
    ("extremely", B_INCR),
    ("fabulously", B_INCR),
    ("flipping", B_INCR),
    ("flippin", B_INCR),
    ("frackin", B_INCR),
    ("fracking", B_INCR),
    ("fricking", B_INCR),
    ("frickin", B_INCR),
    ("frigging", B_INCR),
    ("friggin", B_INCR),
    ("fully", B_INCR),
    ("fuckin", B_INCR),
    ("fucking", B_INCR),
    ("fuggin", B_INCR),
    ("fugging", B_INCR),
    ("greatly", B_INCR),
    ("hella", B_INCR),
    ("highly", B_INCR),
    ("hugely", B_INCR),
    ("incredible", B_INCR),
    ("incredibly", B_INCR),
    ("intensely", B_INCR),
    ("major", B_INCR),
    ("majorly", B_INCR),
    ("more", B_INCR),
    ("most", B_INCR),
    ("particularly", B_INCR),
    ("purely", B_INCR),
    ("quite", B_INCR),
    ("really", B_INCR),
    ("remarkably", B_INCR),
    ("so", B_INCR),
    ("substantially", B_INCR),
    ("thoroughly", B_INCR),
    ("total", B_INCR),
    ("totally", B_INCR),
    ("tremendous", B_INCR),
    ("tremendously", B_INCR),
    ("uber", B_INCR),
    ("unbelievably", B_INCR),
    ("unusually", B_INCR),
    ("utter", B_INCR),
    ("utterly", B_INCR),
    ("very", B_INCR),
    ("almost", B_DECR),
    ("barely", B_DECR),
    ("hardly", B_DECR),
    ("just enough", B_DECR),
    ("kind of", B_DECR),
    ("kinda", B_DECR),
    ("kindof", B_DECR),
    ("kind-of", B_DECR),
    ("less", B_DECR),
    ("little", B_DECR),
    ("marginal", B_DECR),
    ("marginally", B_DECR),
    ("occasional", B_DECR),
    ("occasionally", B_DECR),
    ("partly", B_DECR),
    ("scarce", B_DECR),
    ("scarcely", B_DECR),
    ("slight", B_DECR),
    ("slightly", B_DECR),
    ("somewhat", B_DECR),
    ("sort of", B_DECR),
    ("sorta", B_DECR),
    ("sortof", B_DECR),
    ("sort-of", B_DECR),
];

const SPECIAL_CASES: &[(&str, f64)] = &[
    ("the shit", 3.0),
    ("the bomb", 3.0),
    ("bad ass", 1.5),
    ("badass", 1.5),
    ("bus stop", 0.0),
    ("yeah right", -2.0),
    ("kiss of death", -1.5),
    ("to die for", 3.0),
    ("beating heart", 3.1),
    ("broken heart", -2.9),
];

fn lexicon() -> &'static HashMap<&'static str, f64> {
    static LEXICON: OnceLock<HashMap<&'static str, f64>> = OnceLock::new();
    LEXICON.get_or_init(|| {
        include_str!("../../data/valence.tsv")
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| {
                let (word, value) = line.split_once('\t')?;
                Some((word, value.parse().ok()?))
            })
            .collect()
    })
}

fn booster(word: &str) -> Option<f64> {
    BOOSTERS.iter().find(|(w, _)| *w == word).map(|&(_, v)| v)
}

fn special(phrase: &str) -> Option<f64> {
    SPECIAL_CASES.iter().find(|(w, _)| *w == phrase).map(|&(_, v)| v)
}

fn negated(word: &str) -> bool {
    NEGATE.contains(&word) || word.contains("n't")
}

fn is_upper(word: &str) -> bool {
    word.chars().any(char::is_alphabetic) && !word.chars().any(char::is_lowercase)
}

/// Words as VADER reads them, after reading curly quotes as straight ones and dashes as spaces.
fn tokens(text: &str) -> Vec<String> {
    let text: String = text
        .chars()
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201C}' | '\u{201D}' => '"',
            '\u{2014}' | '\u{2013}' => ' ',
            c => c,
        })
        .collect();
    text.replace("--", " ")
        .split_whitespace()
        .map(|token| {
            let stripped = token.trim_matches(|c: char| c.is_ascii_punctuation());
            if stripped.is_empty() { token } else { stripped }.to_owned()
        })
        .collect()
}

fn scalar(word: &str, lower: &str, valence: f64, cap_differential: bool) -> f64 {
    let Some(mut scalar) = booster(lower) else { return 0.0 };
    if valence < 0.0 {
        scalar = -scalar;
    }
    if is_upper(word) && cap_differential {
        scalar += if valence > 0.0 { C_INCR } else { -C_INCR };
    }
    scalar
}

/// VADER's compound score of one sentence, from -1 (negative) to 1 (positive).
pub fn sentence(text: &str) -> f64 {
    let words = tokens(text);
    let lower: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    let lex = lexicon();
    let capitals = words.iter().filter(|w| is_upper(w)).count();
    let cap_differential = capitals > 0 && capitals < words.len();
    let at = |i: usize, back: usize| i.checked_sub(back).map(|j| lower[j].as_str());
    let mut sentiments = Vec::with_capacity(words.len());
    for (i, word) in words.iter().enumerate() {
        let l = lower[i].as_str();
        let next = lower.get(i + 1).map(String::as_str);
        if booster(l).is_some() || (l == "kind" && next == Some("of")) {
            sentiments.push(0.0);
            continue;
        }
        let Some(&base) = lex.get(l) else {
            sentiments.push(0.0);
            continue;
        };
        let mut valence = base;
        if l == "no" && next.is_some_and(|n| lex.contains_key(n)) {
            valence = 0.0;
        }
        if at(i, 1) == Some("no")
            || at(i, 2) == Some("no")
            || (at(i, 3) == Some("no") && matches!(at(i, 1), Some("or" | "nor")))
        {
            valence = base * N_SCALAR;
        }
        if is_upper(word) && cap_differential {
            valence += if valence > 0.0 { C_INCR } else { -C_INCR };
        }
        for start in 0..3 {
            let Some(before) = at(i, start + 1) else { break };
            if lex.contains_key(before) {
                continue;
            }
            let damping = [1.0, 0.95, 0.9][start];
            valence += scalar(&words[i - start - 1], before, valence, cap_differential) * damping;
            valence = negation(valence, &at, i, start);
            if start == 2 {
                valence = idioms(valence, &lower, i);
            }
        }
        if at(i, 1) == Some("least") && !(i > 1 && matches!(at(i, 2), Some("at" | "very"))) {
            valence *= N_SCALAR;
        }
        sentiments.push(valence);
    }
    if let Some(but) = lower.iter().position(|w| w == "but") {
        for (i, sentiment) in sentiments.iter_mut().enumerate() {
            *sentiment *= match i.cmp(&but) {
                std::cmp::Ordering::Less => 0.5,
                std::cmp::Ordering::Greater => 1.5,
                std::cmp::Ordering::Equal => 1.0,
            };
        }
    }
    let mut sum: f64 = sentiments.iter().sum();
    let exclamations = text.matches('!').count().min(4) as f64 * 0.292;
    let questions = match text.matches('?').count() {
        0 | 1 => 0.0,
        n @ 2..=3 => n as f64 * 0.18,
        _ => 0.96,
    };
    if sum > 0.0 {
        sum += exclamations + questions;
    } else if sum < 0.0 {
        sum -= exclamations + questions;
    }
    (sum / (sum * sum + 15.0).sqrt()).clamp(-1.0, 1.0)
}

fn negation<'a>(valence: f64, at: &impl Fn(usize, usize) -> Option<&'a str>, i: usize, start: usize) -> f64 {
    let word = |back| at(i, back).unwrap_or_default();
    match start {
        0 if negated(word(1)) => valence * N_SCALAR,
        1 if word(2) == "never" && matches!(word(1), "so" | "this") => valence * 1.25,
        1 if word(2) == "without" && word(1) == "doubt" => valence,
        1 if negated(word(2)) => valence * N_SCALAR,
        2 if (word(3) == "never" && matches!(word(2), "so" | "this")) || matches!(word(1), "so" | "this") => {
            valence * 1.25
        }
        2 if word(3) == "without" && (word(2) == "doubt" || word(1) == "doubt") => valence,
        2 if negated(word(3)) => valence * N_SCALAR,
        _ => valence,
    }
}

fn idioms(mut valence: f64, lower: &[String], i: usize) -> f64 {
    let join = |range: std::ops::Range<usize>| lower[range].join(" ");
    let (three_one, three_two) = if i >= 3 { (join(i - 3..i), join(i - 3..i - 1)) } else { Default::default() };
    let two_one = join(i - 2..i);
    let before = [join(i - 1..i + 1), join(i - 2..i + 1), two_one.clone(), three_one.clone(), three_two.clone()];
    if let Some(value) = before.iter().find_map(|phrase| special(phrase)) {
        valence = value;
    }
    for length in [2, 3] {
        if let Some(value) = (i + length <= lower.len()).then(|| join(i..i + length)).and_then(|p| special(&p)) {
            valence = value;
        }
    }
    for phrase in [three_one, three_two, two_one] {
        if let Some(boost) = booster(&phrase) {
            valence += boost;
        }
    }
    valence
}

#[cfg(test)]
mod tests {
    use super::sentence;

    #[test]
    fn follows_vader_on_its_own_examples() {
        // vaderSentiment 3.3.2 polarity_scores(...)["compound"].
        let cases = [
            ("VADER is smart, handsome, and funny.", 0.8316),
            ("VADER is not smart, handsome, nor funny.", -0.7424),
            ("VADER is very smart, handsome, and funny.", 0.8545),
            ("The book was good.", 0.4404),
            ("The book was kind of good.", 0.3832),
            ("At least it isn't a horrible book.", 0.431),
            ("Today SUX!", -0.5461),
            ("Not bad at all", 0.431),
        ];
        for (text, expected) in cases {
            let found = sentence(text);
            assert!((found - expected).abs() < 5e-4, "{text}: {found} against {expected}");
        }
    }

    #[test]
    fn curly_quotes_and_dashes_are_read() {
        assert!(
            (sentence("“I don’t love it—not at all.”") - sentence("\"I don't love it - not at all.\"")).abs() < 1e-12
        );
        assert!(sentence("No, it was terrible.") < 0.0);
    }
}
