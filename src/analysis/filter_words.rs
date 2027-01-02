use super::Finding;
use crate::lexicon::{Lexicons, Start};
use crate::{Document, SentenceRef};

pub fn find(doc: &Document, lex: &Lexicons) -> Vec<Finding> {
    super::style::find(doc, lex, &[crate::Diagnostic::Filter])
}

/// Whether a filter word is a noun here ("the smell", "a quick look"), attributes a quotation
/// ("“Quite so,” observed Holmes"), or says how something seems ("he looked tired") or what is
/// known of it ("she had heard of him"), rather than filtering the scene.
pub(crate) fn other_use(prose: &str, sentence: SentenceRef<'_>, i: usize, lex: &Lexicons) -> bool {
    noun(sentence, i) || attributes(prose, sentence, i, lex) || describes(prose, sentence, i) || seems(sentence, i)
}

/// Emphasis marks and a space. A blanked code span between two words leaves a longer gap.
const LONGEST_GAP: usize = 4;

/// "The hall smelled of wool" describes the hall, not someone smelling it.
fn describes(prose: &str, sentence: SentenceRef<'_>, i: usize) -> bool {
    let word = sentence.words.at(i);
    matches!(word.lower.as_str(), "smell" | "smells" | "smelled" | "smelt" | "taste" | "tastes" | "tasted")
        && sentence.words.get(i + 1).is_some_and(|next| {
            matches!(next.lower.as_str(), "of" | "like")
                && next.span.start - word.span.end <= LONGEST_GAP
                && prose[word.span.end..next.span.start].chars().all(|c| c.is_whitespace() || matches!(c, '*' | '_'))
        })
}

/// "He looked tired" and "she had heard of him" are not someone looking or listening.
fn seems(sentence: SentenceRef<'_>, i: usize) -> bool {
    let word = |at: usize| sentence.words.get(at).map_or("", |word| word.lower.as_str());
    let next = word(i + 1);
    match word(i) {
        "look" | "looks" | "looked" | "looking" => {
            super::agreement::is_quality(next)
                || next == "like"
                || next == "as" && matches!(word(i + 2), "if" | "though")
        }
        "hear" | "hears" | "heard" | "hearing" => next == "of",
        _ => false,
    }
}

fn noun(sentence: SentenceRef<'_>, i: usize) -> bool {
    let words = sentence.words;
    let word = words.at(i).lower.as_str();
    // "this felt wrong", "the dog that smelled" keep their verbs.
    let past = word.ends_with("ed") || matches!(word, "felt" | "heard" | "knew" | "saw");
    let determiner = |at: usize| match words.at(at).lower.as_str() {
        "a" | "an" | "the" | "my" | "his" | "her" | "its" | "their" | "our" | "your" | "no" | "some" | "any" => true,
        "this" | "that" => !past,
        other => !past && !word.ends_with("ing") && other.ends_with("'s"),
    };
    let adjectives = if past {
        0
    } else {
        words.slice(..i).rev().take(3).take_while(|word| super::agreement::is_adjective(word.lower)).count()
    };
    i > adjectives && determiner(i - adjectives - 1)
}

fn attributes(prose: &str, sentence: SentenceRef<'_>, i: usize, lex: &Lexicons) -> bool {
    let words = sentence.words;
    let start = Start::new(prose, sentence, i);
    if lex.tags.speech_at(start).is_none() && lex.tags.thought.match_at(start).is_none() {
        return false;
    }
    let after = prose[words.at(i).span.end..].trim_start_matches([',', ':']).trim_start();
    after.starts_with(['"', '“'])
        || words.slice(i.saturating_sub(2)..=i).any(|word| prose[..word.span.start].trim_end().ends_with(['"', '”']))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str, lex: &Lexicons) -> Vec<String> {
        let doc = Document::parse("t", text.to_owned(), crate::Format::Plain);
        find(&doc, lex).into_iter().map(|f| f.message).collect()
    }

    #[test]
    fn perception_is_kept_apart_from_sensory_description() {
        let lex = Lexicons::default();
        let found = |text: &str| {
            let doc = Document::parse("test.md", text.to_owned(), crate::Format::Markdown);
            find(&doc, &lex).iter().map(|finding| doc.text(finding.span).to_owned()).collect::<Vec<_>>()
        };
        let text = "The lobby **smelled** of wool. The soup tasted **LIKE** smoke.\n\n\
                    “I think I know,” she said.\n\nShe noticed the open door. She smelled smoke. She tasted `smoke` of course.";
        assert_eq!(found(text), ["noticed", "smelled", "tasted"]);
        let text = "She smelled, like, smoke. She tasted. Of course it was bitter.\n\n\
                    She smelled\n\nlike nothing before. She tasted “like” as a word.";
        assert_eq!(found(text), ["smelled", "tasted", "smelled", "tasted"]);
        assert_eq!(
            found("She began to realise the truth. She began to realize it."),
            ["began to", "realise", "began to", "realize"]
        );
    }

    #[test]
    fn nouns_speech_and_attributions_are_not_filters() {
        let mut lex = Lexicons::default();
        for text in [
            "The smell was strong.",
            "He took a quick look and checked her watch.",
            "That thought was his hearing at work.",
            "“I think you saw it,” he said.",
            "“Quite so,” observed Holmes.",
            "It had a sharp, curious look.",
            "He looked tired. He looked as if he had run.",
            "Nobody had heard of him.",
        ] {
            assert!(found(text, &lex).is_empty(), "{text}: {:?}", found(text, &lex));
        }
        assert_eq!(found("She saw the door open.", &lex), ["saw"]);
        assert_eq!(found("The old man looked up. This felt wrong.", &lex), ["looked", "felt"]);
        assert_eq!(
            found("He looked out. He looked straight at it. He heard the sea.", &lex),
            ["looked", "looked", "heard"]
        );
        assert_eq!(found("She could see the sea.", &lex), ["could see"]);
        lex.filter.in_quotes = true;
        assert_eq!(found("“I think so,” he said.", &lex), ["think"]);
        lex.filter.enable(crate::lexicon::FilterKind::Sensory, false);
        assert_eq!(found("She saw it and realized why.", &lex), ["realized"]);
    }
}
