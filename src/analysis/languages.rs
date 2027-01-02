//! Opt-in style checks using the caller's language-specific lists.
use crate::lexicon::{PhraseSet, Start};
use crate::{CancellationToken, Document, Finding, SentenceRef, Span, WordRef};

/// Passive constructions with lowercase, space-separated forms. Exclusions override all matches.
#[derive(Clone, Copy, Debug)]
pub enum Passive<'a> {
    /// Auxiliary, up to two intervening words, participle and agent preposition.
    Agent { auxiliaries: &'a str, endings: &'a str, irregular: &'a str, exclusions: &'a str, prepositions: &'a str },
    /// Auxiliary followed within twelve words by a clause-final participle.
    German { auxiliaries: &'a str, irregular: &'a str, exclusions: &'a str },
}

/// Find only the supplied style categories, returning absolute source spans in reading order.
///
/// # Errors
/// Returns an error on cancellation without exposing partial findings.
pub fn find(
    doc: &Document,
    filler: Option<&PhraseSet>,
    cliche: Option<&PhraseSet>,
    redundancy: Option<&PhraseSet>,
    passive: Option<Passive<'_>>,
    cancel: &CancellationToken,
) -> Result<Vec<Finding>, &'static str> {
    let check = || if cancel.is_cancelled() { Err("style check cancelled") } else { Ok(()) };
    check()?;
    let lists = [
        (filler, "filler", "Filler phrase"),
        (cliche, "cliche", "Cliché"),
        (redundancy, "redundancy", "Redundant phrase"),
    ];
    let mut findings = Vec::new();
    if passive.is_none() && lists.iter().all(|(set, ..)| set.is_none_or(PhraseSet::is_empty)) {
        return Ok(findings);
    }
    for sentence in doc.sentences() {
        let mut next = [0; 3];
        for i in 0..sentence.words.len() {
            check()?;
            let start = Start::new(&doc.prose, sentence, i);
            for ((set, rule, message), at) in lists.into_iter().zip(&mut next) {
                if i >= *at
                    && let Some(hit) = set.and_then(|set| set.match_at(start))
                {
                    *at = hit.next;
                    findings.push(Finding { rule, message: message.into(), span: hit.span });
                }
            }
            if let Some(span) = passive.and_then(|p| p.span_at(&doc.prose, sentence, i)) {
                findings.push(Finding { rule: "passive", message: "Passive voice".into(), span });
            }
        }
    }
    check()?;
    Ok(findings)
}

fn listed(forms: &str, word: &str) -> bool {
    forms.split_ascii_whitespace().any(|form| form == word)
}

fn regular_german(word: &str) -> bool {
    const PREFIXES: &[&str] =
        &["ge", "ver", "er", "be", "zer", "ent", "abge", "ange", "aufge", "ausge", "einge", "mitge", "zuge", "umge"];
    word.ends_with('t')
        && (word.ends_with("iert") || PREFIXES.iter().any(|&prefix| word.starts_with(prefix)))
        && word.chars().filter(|c| c.is_alphabetic()).nth(5).is_some()
}

impl Passive<'_> {
    fn span_at(self, prose: &str, sentence: SentenceRef<'_>, i: usize) -> Option<Span> {
        let (auxiliaries, irregular, exclusions, distance) = match self {
            Self::Agent { auxiliaries, irregular, exclusions, .. } => (auxiliaries, irregular, exclusions, 3),
            Self::German { auxiliaries, irregular, exclusions } => (auxiliaries, irregular, exclusions, 12),
        };
        let words = sentence.words;
        let first = words.at(i);
        let (start, auxiliary) = if let Some((prefix, verb)) = first.lower.rsplit_once('\'') {
            if prefix == "s" {
                return None;
            }
            let (_, original) = first.span.slice(prose).rsplit_once(['\'', '’'])?;
            (first.span.end - original.len(), verb)
        } else {
            (first.span.start, first.lower.as_str())
        };
        if !listed(auxiliaries, auxiliary) {
            return None;
        }
        let adjacent = |a: WordRef<'_>, b: WordRef<'_>| {
            prose[a.span.end..b.span.start].chars().all(|c| matches!(c, ' ' | '\u{a0}' | '\u{202f}'))
        };
        if i > 0 {
            let previous = words.at(i - 1);
            if adjacent(previous, first) && (previous.lower == "se" || listed(auxiliaries, previous.lower)) {
                return None;
            }
        }
        let mut previous = first;
        for j in i + 1..=i + distance {
            let candidate = words.get(j)?;
            let word = candidate.lower.as_str();
            if !adjacent(previous, candidate) || word == "se" || word.starts_with("s'") {
                return None;
            }
            previous = candidate;
            let regular = match self {
                Self::Agent { endings, prepositions, .. } => {
                    let prep = words.get(j + 1)?;
                    let agent = prep.lower.split_once('\'').map_or(prep.lower.as_str(), |(word, _)| word);
                    if !listed(prepositions, agent) || !adjacent(candidate, prep) {
                        continue;
                    }
                    endings.split_ascii_whitespace().any(|ending| word.ends_with(ending))
                        && word.chars().filter(|c| c.is_alphabetic()).nth(4).is_some()
                }
                Self::German { .. } => {
                    let rest = prose[candidate.span.end..sentence.span.end].trim_start();
                    if !rest.is_empty()
                        && !rest.starts_with([',', ';', ':', '.', '!', '?', '…', '—', '–', '»', '“', '"'])
                    {
                        continue;
                    }
                    regular_german(word)
                }
            };
            if !listed(exclusions, word) && (listed(irregular, word) || regular) {
                return Some(Span::new(start, candidate.span.end));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Format;

    const AGENT: Passive<'static> = Passive::Agent {
        auxiliaries: "fue est a été era stata foi",
        endings: "ada ée",
        irregular: "aperta feita",
        exclusions: "cansada",
        prepositions: "por par dalla dall",
    };
    const GERMAN: Passive<'static> =
        Passive::German { auxiliaries: "wurde wird", irregular: "gefunden", exclusions: "gewohnt" };

    fn passives(text: &str, rule: Passive<'_>) -> Vec<String> {
        let doc = Document::mechanical("t", text, Format::Plain);
        find(&doc, None, None, None, Some(rule), &CancellationToken::default())
            .unwrap()
            .into_iter()
            .map(|f| {
                assert_eq!((f.rule, f.message.as_str()), ("passive", "Passive voice"));
                doc.text(f.span).to_owned()
            })
            .collect()
    }

    #[test]
    fn phrases_keep_original_spans_and_take_the_longest_match_per_list() {
        let doc = Document::with_blocks(
            "t",
            "Été.\nÀ VRAI dire, aujourd’hui il faut monter en haut. A vrai.".into(),
            vec!["Été.\n".len()],
        )
        .unwrap();
        let filler = PhraseSet::from_literal(["à vrai", "à vrai dire", "vrai dire"]).unwrap();
        let cliche = PhraseSet::from_literal(["aujourd'hui"]).unwrap();
        let redundancy = PhraseSet::from_literal(["monter en haut"]).unwrap();
        let cancel = CancellationToken::default();
        assert!(find(&doc, None, None, None, None, &cancel).unwrap().is_empty());
        let hits = find(&doc, Some(&filler), Some(&cliche), Some(&redundancy), None, &cancel).unwrap();
        assert_eq!(
            hits.iter().map(|f| (f.rule, f.message.as_str(), doc.text(f.span))).collect::<Vec<_>>(),
            [
                ("filler", "Filler phrase", "À VRAI dire"),
                ("cliche", "Cliché", "aujourd’hui"),
                ("redundancy", "Redundant phrase", "monter en haut"),
            ]
        );
        cancel.cancel();
        assert!(find(&doc, Some(&filler), None, None, None, &cancel).is_err());
    }

    #[test]
    fn agent_constructions_stop_before_the_preposition_and_keep_compound_auxiliaries() {
        let text =
            "La carta fue firmada por Ana. Elle a été signée par Luc. Era stata aperta dalla zia. Foi feita por Ana.";
        assert_eq!(passives(text, AGENT), ["fue firmada", "a été signée", "Era stata aperta", "Foi feita"]);
        let text = "Fue atada por Ana. Fue al fin lavada por Ana.";
        assert_eq!(passives(text, AGENT), ["Fue atada", "Fue al fin lavada"]);
        assert_eq!(passives("C’est signée par Luc. Era aperta dall’amica.", AGENT), ["est signée", "Era aperta"]);
        for text in [
            "Fue firmada ayer.",
            "Fue ya al fin firmada por Ana.",
            "Fue, firmada por Ana.",
            "Fue\nfirmada por Ana.",
            "Fue firmada, por Ana.",
            "Fue cansada por Ana.",
            "Elle est usée par le temps.",
            "Se fue firmada por Ana.",
            "Elle s’est levée par hasard.",
        ] {
            assert!(passives(text, AGENT).is_empty(), "{text}");
        }
    }

    #[test]
    fn editor_blocks_stop_both_phrases_and_passives() {
        let doc = Document::with_blocks("t", "Fue\nfirmada por Ana.".into(), vec![4]).unwrap();
        let list = PhraseSet::from_literal(["fue firmada"]).unwrap();
        assert!(find(&doc, Some(&list), None, None, Some(AGENT), &CancellationToken::default()).unwrap().is_empty());
    }

    #[test]
    fn german_requires_a_clause_final_participle_within_twelve_words() {
        let text = "Das Bild wurde im Park gefunden. Es wurde fotografiert, dann wurde es gehört. Es wurde gekauft.";
        assert_eq!(
            passives(text, GERMAN),
            ["wurde im Park gefunden", "wurde fotografiert", "wurde es gehört", "wurde gekauft"]
        );
        for text in [
            "Es wurde gefunden gestern.",
            "Es wurde im Park, gefunden.",
            "Es wird bald gehen.",
            "Es wurde gewohnt.",
            "Es wurde geölt.",
        ] {
            assert!(passives(text, GERMAN).is_empty(), "{text}");
        }
        for distance in 11..=13 {
            let text = format!("Es wurde {}gefunden.", "hier ".repeat(distance - 1));
            assert_eq!(passives(&text, GERMAN).len(), usize::from(distance <= 12));
        }
    }
}
