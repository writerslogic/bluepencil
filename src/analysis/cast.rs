use std::collections::HashMap;

use schemars::JsonSchema;
use serde::Serialize;

use super::echoes::proper_nouns;
use crate::document::Document;
use crate::lexicon::Lexicons;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct NameVariant {
    pub spelling: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct NameCluster {
    pub variants: Vec<NameVariant>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SectionMentions {
    pub section: String,
    pub names: Vec<NameVariant>,
}

/// Character name mentions per section (or per file, for a document with no headings),
/// most-mentioned first. `ignore` drops names that aren't characters, same list
/// `continuity` uses for spelling-drift false positives.
pub fn mentions_by_section(doc: &Document, ignore: &std::collections::HashSet<String>) -> Vec<SectionMentions> {
    let names = proper_nouns(doc);
    // "Li" and "Xi" are people; "LI" and "XI" are chapters unless the name is also written out.
    let written: std::collections::HashSet<&str> = doc
        .words()
        .filter(|w| roman_numeral(base(&w.lower)) && doc.text(w.span).chars().nth(1).is_some_and(char::is_lowercase))
        .map(|w| base(&w.lower))
        .collect();
    let numeral = |name: &str| roman_numeral(name) && !written.contains(name);
    let mut out: Vec<(Option<usize>, HashMap<String, usize>)> = Vec::new();
    for p in &doc.paragraphs {
        let counts = match out.last_mut() {
            Some((sec, m)) if *sec == p.section => m,
            _ => {
                out.push((p.section, HashMap::new()));
                &mut out.last_mut().unwrap().1
            }
        };
        for w in p.sentences.iter().flat_map(|s| &s.words) {
            let name = base(&w.lower);
            if (names.contains(name) || names.contains(w.lower.as_str())) && !numeral(name) && !ignore.contains(name) {
                *counts.entry(name.to_owned()).or_default() += 1;
            }
        }
    }
    out.into_iter()
        .filter(|(_, counts)| !counts.is_empty())
        .map(|(sec, counts)| {
            let mut variants: Vec<NameVariant> =
                counts.into_iter().map(|(spelling, count)| NameVariant { spelling, count }).collect();
            variants.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.spelling.cmp(&b.spelling)));
            SectionMentions { section: doc.section_title(sec).to_string(), names: variants }
        })
        .collect()
}

/// Proper nouns across `docs` likely to be the same name spelled inconsistently: a single
/// edit apart for a name up to 7 letters ("Sara"/"Sarah"), two for anything longer, since a
/// longer name has more room for an edit that's still recognizably the same word. Names of 3
/// letters or fewer never cluster: at that length a single edit turns one real name into
/// another real name too often to be useful ("Jon"/"Ron").
///
/// `ignore` names are dropped before clustering, for a pair of genuinely distinct characters
/// this happens to flag.
///
/// Two spellings that English uses as separate names ("Jane"/"June") are two people unless they
/// sound alike ("Sara"/"Sarah"), and a name with its own plural or adjective ("Burtons",
/// "Indian") is one name spelled correctly.
pub fn name_variants(
    docs: &[Document],
    lex: &Lexicons,
    ignore: &std::collections::HashSet<String>,
) -> Vec<NameCluster> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for doc in docs {
        let names = proper_nouns(doc);
        for (word, count) in doc.frequencies() {
            let name = base(word);
            if (names.contains(name) || names.contains(word)) && !roman_numeral(name) && !ignore.contains(name) {
                *counts.entry(name.to_owned()).or_default() += count;
            }
        }
    }

    let mut names: Vec<String> = counts.keys().cloned().collect();
    names.sort();

    let known = |name: &str| lex.english_frequency.per_million(name).is_some();
    let drifted = |a: &str, b: &str, threshold: usize| {
        edit_distance(a, b) <= threshold && !inflected(a, b) && (!known(a) || !known(b) || sound(a) == sound(b))
    };
    let mut clusters: Vec<Vec<String>> = Vec::new();
    for name in names {
        if name.chars().count() <= 3 {
            clusters.push(vec![name]);
            continue;
        }
        let threshold = if name.chars().count() > 7 { 2 } else { 1 };
        // `all`, not `any`: matching one close member would chain "lana"/"lano"/"lena" into one cluster.
        match clusters
            .iter_mut()
            .find(|c| c.iter().all(|existing| existing.chars().count() > 3 && drifted(existing, &name, threshold)))
        {
            Some(cluster) => cluster.push(name),
            None => clusters.push(vec![name]),
        }
    }

    let mut out: Vec<NameCluster> = clusters
        .into_iter()
        .filter(|c| c.len() > 1)
        .map(|c| {
            let mut variants: Vec<NameVariant> =
                c.into_iter().map(|spelling| NameVariant { count: counts[&spelling], spelling }).collect();
            variants.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.spelling.cmp(&b.spelling)));
            NameCluster { variants }
        })
        .collect();
    out.sort_by(|a, b| {
        let total = |c: &NameCluster| c.variants.iter().map(|v| v.count).sum::<usize>();
        total(b).cmp(&total(a)).then_with(|| a.variants[0].spelling.cmp(&b.variants[0].spelling))
    });
    out
}

/// A name without its possessive ending.
fn base(word: &str) -> &str {
    ["'s", "’s", "'", "’"].iter().find_map(|ending| word.strip_suffix(ending)).unwrap_or(word)
}

fn roman_numeral(word: &str) -> bool {
    let mut rest = word;
    for (one, five, ten) in [("c", "d", "m"), ("x", "l", "c"), ("i", "v", "x")] {
        if one == "c" {
            rest = rest.trim_start_matches('m');
        }
        let four_or_nine = [ten, five].iter().find_map(|high| rest.strip_prefix(one)?.strip_prefix(high));
        rest = four_or_nine.unwrap_or_else(|| {
            let tail = rest.strip_prefix(five).unwrap_or(rest);
            (0..3).fold(tail, |tail, _| tail.strip_prefix(one).unwrap_or(tail))
        });
    }
    rest.is_empty() && word.len() > 1
}

/// Whether two names are regular forms of one stem: "burton"/"burtons", "india"/"indian",
/// "asiatic"/"asiatics", "englishman"/"englishmen".
fn inflected(a: &str, b: &str) -> bool {
    const ENDINGS: [&str; 27] = [
        "", "s", "es", "n", "ns", "an", "ans", "ian", "ians", "er", "ers", "ess", "ish", "ism", "ist", "ists", "ic",
        "ics", "ical", "al", "als", "ly", "man", "men", "e", "ty", "ties",
    ];
    let shared: usize = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).map(|(x, _)| x.len_utf8()).sum();
    // The endings may begin with the same letters, as in "-man" and "-men".
    (3..=shared).filter(|&at| a.is_char_boundary(at)).any(|at| {
        let (x, y) = (&a[at..], &b[at..]);
        ENDINGS.contains(&x) && ENDINGS.contains(&y) && !matches!((x, y), ("", "e") | ("e", ""))
    })
}

/// A spelling reduced to what is heard, so that "Catherine" and "Katherine" compare equal.
fn sound(name: &str) -> String {
    let spelled = name.replace("ph", "f").replace("ck", "k").replace("ey", "y").replace("ie", "y");
    let mut out = String::new();
    for (at, c) in spelled.chars().enumerate() {
        let heard = match c {
            'h' if at > 0 => continue,
            'c' => 'k',
            'z' => 's',
            'i' => 'y',
            other => other,
        };
        if !out.ends_with(heard) {
            out.push(heard);
        }
    }
    if out.ends_with('e') {
        out.pop();
    }
    out
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        curr[0] = i;
        for j in 1..=b.len() {
            curr[j] = if a[i - 1] == b[j - 1] { prev[j - 1] } else { 1 + prev[j - 1].min(prev[j]).min(curr[j - 1]) };
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

#[cfg(all(test, feature = "graph"))]
mod tests {
    use super::*;
    use crate::Format;

    fn doc(text: &str) -> Document {
        Document::parse("test.md".to_string(), text.to_string(), Format::Markdown)
    }

    #[test]
    fn ordinary_words_inside_name_mentions_are_not_names() {
        let d = doc("Tom saw The Times on the table, and the dog barked. Know Tom? I know him. You know Tom.");
        let sections = mentions_by_section(&d, &std::collections::HashSet::new());
        let names: Vec<_> = sections[0].names.iter().map(|n| (n.spelling.as_str(), n.count)).collect();
        assert_eq!(names, [("tom", 3), ("times", 1)]);
    }

    #[test]
    fn tallies_mentions_per_section() {
        let d = doc("# One\n\nI saw Mara today. I saw Mara again.\n\n# Two\n\nI saw Elaine once.");
        let sections = mentions_by_section(&d, &std::collections::HashSet::new());
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].section, "One");
        assert_eq!(sections[0].names, vec![NameVariant { spelling: "mara".to_string(), count: 2 }]);
        assert_eq!(sections[1].section, "Two");
        assert_eq!(sections[1].names, vec![NameVariant { spelling: "elaine".to_string(), count: 1 }]);
    }

    #[test]
    fn short_names_spelled_like_numerals_are_still_people() {
        let d = doc("We read chapter XIV to Li. I saw Liv with Li’s coat. They said XIV was long. I met Xi.");
        let sections = mentions_by_section(&d, &std::collections::HashSet::new());
        let names: Vec<_> = sections[0].names.iter().map(|n| (n.spelling.as_str(), n.count)).collect();
        assert_eq!(names, [("li", 2), ("liv", 1), ("xi", 1)]);
    }

    #[test]
    fn ignore_list_drops_a_name_from_section_tallies() {
        let d = doc("# One\n\nI saw Mara today. I saw Mara again.");
        let ignore: std::collections::HashSet<String> = ["mara".to_string()].into_iter().collect();
        assert!(mentions_by_section(&d, &ignore).is_empty());
    }

    fn names(docs: &[Document]) -> Vec<Vec<String>> {
        let mut clusters: Vec<Vec<String>> =
            name_variants(docs, &Lexicons::default(), &std::collections::HashSet::new())
                .into_iter()
                .map(|c| c.variants.into_iter().map(|v| v.spelling).collect())
                .collect();
        clusters.sort();
        clusters
    }

    #[test]
    fn flags_a_one_letter_spelling_drift() {
        let docs = [doc("I saw Sara today. I saw Sara again. I met Sarah once. I met Sarah twice.")];
        assert_eq!(names(&docs), vec![vec!["sara".to_string(), "sarah".to_string()]]);
    }

    #[test]
    fn regular_forms_and_separate_names_are_not_drift() {
        let docs = [doc("# XXVI\n\nI met Burton and the Burtons in India. I saw an Indian friend, Jane, and June. \
             Burton's coat was with Jane's. I saw _Burton_ again.\n\n# XXVII\n\nI saw June and Jane in India.")];
        assert!(names(&docs).is_empty(), "{:?}", names(&docs));
        let docs = [doc("I saw Catherine today. I met Katherine once. I saw Lanyon and then Lanyan.")];
        assert_eq!(names(&docs), [["catherine", "katherine"], ["lanyan", "lanyon"]]);
    }

    #[test]
    fn does_not_flag_unrelated_names() {
        let docs = [doc("I met Elaine and Marcus. I saw Elaine leave. I saw Marcus stay.")];
        assert!(names(&docs).is_empty());
    }

    #[test]
    fn short_names_never_cluster() {
        let docs = [doc("I called Jon and Ron. I saw Jon leave. I saw Ron stay.")];
        assert!(names(&docs).is_empty());
    }

    #[test]
    fn ignore_list_suppresses_a_cluster() {
        let docs = [doc("I saw Sara today. I saw Sara again. I met Sarah once. I met Sarah twice.")];
        let ignore: std::collections::HashSet<String> = ["sara".to_string()].into_iter().collect();
        assert!(name_variants(&docs, &Lexicons::default(), &ignore).is_empty());
    }

    #[test]
    fn clusters_across_multiple_documents() {
        let docs = [doc("I saw Sara today. I saw Sara again."), doc("I met Sarah once. I met Sarah twice.")];
        assert_eq!(names(&docs), vec![vec!["sara".to_string(), "sarah".to_string()]]);
    }

    #[test]
    fn does_not_chain_through_a_bridge_name() {
        let docs = [doc("I saw Lana and Lano and Lena today. I saw Lana again. I saw Lano again. I saw Lena again.")];
        assert_eq!(names(&docs), vec![vec!["lana".to_string(), "lano".to_string()]]);
    }

    #[test]
    fn ranks_the_most_used_cluster_first() {
        let mut text = String::new();
        for _ in 0..20 {
            text.push_str("I saw Marcus today. ");
        }
        text.push_str("I saw Markus once. I saw Sara today. I saw Sarah once.");
        let docs = [doc(&text)];
        let clusters = name_variants(&docs, &Lexicons::default(), &std::collections::HashSet::new());
        assert_eq!(clusters.len(), 2);
        let total: usize = clusters[0].variants.iter().map(|v| v.count).sum();
        assert!(clusters[0].variants.iter().any(|v| v.spelling == "marcus"), "expected marcus cluster first");
        assert!(total > 20, "expected the high-usage cluster ranked first: {clusters:?}");
    }
}
