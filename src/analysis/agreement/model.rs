use super::{
    ADJECTIVE, ADVERB, FINITE, PARTICIPLE, PLURAL, SINGULAR, THIRD_VERB, Verb, auxiliary, determiner, lower,
    preposition, pronoun, tags,
};
use crate::{Document, Sentence, Word};

pub(super) const MAX_ADJUSTMENT: i16 = 7;
const WEIGHTS: &[u8; 4096] = include_bytes!("../../../data/agreement_role_weights.bin");
const UNITS: i16 = 16;

pub(super) fn adjustment(doc: &Document, sentence: &Sentence, at: usize, verb: Verb) -> i16 {
    let score: i16 = features(doc, sentence, at, verb).into_iter().map(|i| i16::from(WEIGHTS[i] as i8)).sum();
    (score / UNITS).clamp(-MAX_ADJUSTMENT, MAX_ADJUSTMENT)
}

fn features(doc: &Document, sentence: &Sentence, at: usize, verb: Verb) -> [usize; 14] {
    let words = &sentence.words;
    let adjoining = |from: usize, to: usize| {
        let span = crate::Span::new(words[from].span.end, words[to].span.start);
        span.len() <= 96 && span.slice(&doc.prose).chars().all(char::is_whitespace)
    };
    let left = at.checked_sub(1).filter(|&i| adjoining(i, at));
    let right = (at + 1 < words.len() && adjoining(at, at + 1)).then_some(at + 1);
    let left2 = left.and_then(|i| i.checked_sub(1)).filter(|&i| adjoining(i, i + 1));
    let right2 = right.map(|i| i + 1).filter(|&i| i < words.len() && adjoining(i - 1, i));
    let get = |offset: Option<usize>| offset.map(|i| &words[i]);
    let [l2, l, r, r2] = [get(left2), get(left), get(right), get(right2)];
    let [a, b, c, d] = [class(l2), class(l), class(r), class(r2)];
    let word = lower(&words[at]);
    let lemma = match verb {
        Verb::Be => "be",
        Verb::Was => "was",
        Verb::Do => "do",
        Verb::Have => "have",
        Verb::Lexical(alternate) if tags(word) & THIRD_VERB != 0 => alternate,
        Verb::Lexical(_) => word,
    };
    [
        0,
        index(1, &[a]),
        index(2, &[b]),
        index(3, &[c]),
        index(4, &[d]),
        index(5, &[b, c]),
        index(6, &[a, b]),
        index(7, &[c, d]),
        index(8, lemma.as_bytes()),
        index(9, l.map_or(b"" as &[u8], |w| lower(w).as_bytes())),
        index(10, r.map_or(b"" as &[u8], |w| lower(w).as_bytes())),
        index(hash(11, lemma.as_bytes()), &[b]),
        index(hash(12, lemma.as_bytes()), &[c]),
        index(13, &[u8::from(at == 0), b, c]),
    ]
}

fn hash(seed: u32, bytes: &[u8]) -> u32 {
    bytes.iter().fold(2_166_136_261 ^ seed, |h, &b| (h ^ u32::from(b)).wrapping_mul(16_777_619))
}

fn index(seed: u32, bytes: &[u8]) -> usize {
    1 + hash(seed, bytes) as usize % (WEIGHTS.len() - 1)
}

fn class(word: Option<&Word>) -> u8 {
    let Some(word) = word else { return 0 };
    let word = lower(word);
    match word {
        "to" => 1,
        "that" | "which" | "who" => 2,
        "and" | "or" | "but" => 3,
        "me" | "him" | "her" | "us" | "them" => 4,
        "not" | "never" => 5,
        _ if pronoun(word).is_some() => 6,
        _ if determiner(word) != 0 => 7,
        _ if preposition(word) => 8,
        _ if auxiliary(word) => 9,
        _ => {
            let flags = tags(word);
            match flags & (SINGULAR | PLURAL | FINITE) {
                SINGULAR => 10,
                PLURAL => 11,
                FINITE => 12,
                0 if flags & ADJECTIVE != 0 => 13,
                0 if flags & ADVERB != 0 => 14,
                0 if flags & PARTICIPLE != 0 => 15,
                0 => 16,
                _ => 17,
            }
        }
    }
}

#[cfg(test)]
mod training {
    use super::*;
    use std::io::{BufRead, Write};

    #[test]
    #[ignore = "requires an aligned, pinned treebank training file"]
    fn export_role_features() -> Result<(), Box<dyn std::error::Error>> {
        let directory = std::path::PathBuf::from(std::env::var("BLUEPENCIL_ROLE_TRAINING")?);
        let inputs = std::io::BufReader::new(std::fs::File::open(directory.join("role-labels.jsonl"))?);
        let mut output = std::io::BufWriter::new(std::fs::File::create(directory.join("role-features.tsv"))?);
        for line in inputs.lines() {
            let (text, mut labels): (String, Vec<(usize, bool)>) = serde_json::from_str(&line?)?;
            let doc = Document::mechanical("role training", text, crate::Format::Plain);
            labels.reverse();
            for s in doc.paragraphs.iter().flat_map(|p| &p.sentences) {
                for (i, word) in s.words.iter().enumerate() {
                    while labels.last().is_some_and(|label| label.0 < word.span.start) {
                        labels.pop();
                    }
                    if let Some((start, finite)) = labels.last().copied()
                        && start == word.span.start
                        && let Some(verb) = super::super::lattice::model_verb(lower(word))
                    {
                        write!(output, "{}", u8::from(finite))?;
                        for feature in features(&doc, s, i, verb) {
                            write!(output, "\t{feature}")?;
                        }
                        writeln!(output)?;
                    }
                }
            }
        }
        output.flush()?;
        Ok(())
    }
}
