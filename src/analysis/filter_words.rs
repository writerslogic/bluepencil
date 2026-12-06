use super::{Finding, phrase_findings};
use crate::document::Document;
use crate::lexicon::Lexicons;

pub fn find(doc: &Document, lex: &Lexicons) -> Vec<Finding> {
    phrase_findings(doc, &lex.filter, "filter")
}

/// Filter-word observations for revision, excluding dialogue and sensory descriptions.
pub fn find_contextual(doc: &Document, lex: &Lexicons) -> Vec<Finding> {
    let mut findings = find(doc, lex);
    findings.retain(|finding| !doc.in_dialogue(finding.span) && !sensory_description(doc, finding));
    findings
}

fn sensory_description(doc: &Document, finding: &Finding) -> bool {
    if !matches!(finding.message.as_str(), "smell" | "smells" | "smelled" | "smelt" | "taste" | "tastes" | "tasted") {
        return false;
    }

    let end = finding.span.end;
    let next = doc
        .paragraphs
        .get(doc.paragraphs.partition_point(|p| p.span.end < end))
        .and_then(|p| p.sentences.get(p.sentences.partition_point(|s| s.span.end < end)))
        .and_then(|s| s.words.get(s.words.partition_point(|w| w.span.start < end)));

    next.is_some_and(|word| {
        let gap = end..word.span.start;
        matches!(word.lower.as_str(), "of" | "like")
            && doc.prose[gap.clone()].chars().all(char::is_whitespace)
            && doc.source[gap].chars().all(|c| c.is_whitespace() || matches!(c, '*' | '_'))
    })
}

#[cfg(test)]
mod tests {
    use super::{find, find_contextual};
    use crate::{Document, Format, Lexicons};

    #[test]
    fn flags_the_british_spelling_the_same_as_the_american_one() {
        let lex = Lexicons::default();
        let doc = Document::parse(
            "test.md".to_string(),
            "She began to realize the truth. She began to realise the truth.".to_string(),
            Format::Markdown,
        );
        let findings = find(&doc, &lex);
        assert!(findings.iter().any(|f| f.message == "realize"));
        assert!(findings.iter().any(|f| f.message == "realise"));
    }

    #[test]
    fn contextual_findings_distinguish_description_and_dialogue_from_narrated_perception() {
        let text = "The lobby **smelled** of wool. The soup tasted **LIKE** smoke.\n\n\
                    “I think I know,” she said.\n\nShe noticed the open door. She smelled smoke. She tasted `smoke` of course.";
        let doc = Document::parse("test.md", text, Format::Markdown);
        let lex = Lexicons::default();
        let findings = find_contextual(&doc, &lex);
        let retained: Vec<_> = findings.iter().map(|finding| doc.text(finding.span)).collect();
        assert_eq!(retained, ["noticed", "smelled", "tasted"]);
        assert_eq!(find(&doc, &lex).len(), 7);
    }

    #[test]
    fn contextual_findings_keep_perception_separated_from_of_or_like() {
        let text = "She smelled, like, smoke. She tasted. Of course it was bitter.\n\n\
                    She smelled\n\nlike nothing before. She tasted “like” as a word.";
        let doc = Document::parse("test.txt", text, Format::Plain);
        let lex = Lexicons::default();
        let findings = find_contextual(&doc, &lex);
        let retained: Vec<_> = findings.iter().map(|finding| doc.text(finding.span)).collect();
        assert_eq!(retained, ["smelled", "tasted", "smelled", "tasted"]);
    }
}
