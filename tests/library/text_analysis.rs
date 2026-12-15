use bluepencil::analysis::diff::{ChangeKind, WordDiff, word_diff};
use bluepencil::analysis::passive;
use bluepencil::analysis::repetition::repeats;
use bluepencil::{Document, Format, Lexicons};

fn plain(text: &str) -> Document {
    Document::parse("t", text, Format::Plain)
}

fn words(text: &str) -> Vec<String> {
    plain(text).words().map(|w| w.lower.as_str().to_owned()).collect()
}

fn sentences(text: &str) -> Vec<String> {
    let doc = plain(text);
    doc.sentences().map(|s| doc.text(s.span).to_string()).collect()
}

fn passive_messages(text: &str) -> Vec<String> {
    passive::find(&plain(text), &Lexicons::default()).into_iter().map(|f| f.message).collect()
}

fn phrases(text: &str, min: usize, max: usize, min_count: usize) -> Vec<String> {
    repeats(&plain(text), &Lexicons::default(), min, max, min_count).into_iter().map(|r| r.phrase).collect()
}

fn changed(diff: &WordDiff, kind: ChangeKind) -> Vec<&str> {
    diff.changes.iter().filter(|c| c.tag == kind).map(|c| c.word.as_str()).collect()
}

#[test]
fn tokenization() {
    let cases: &[(&str, &[&str])] = &[
        ("Don\u{2019}t call a well-known man-of-war.", &["don't", "call", "a", "well-known", "man-of-war"]),
        ("Wait\u{2014}no - 1987 was the year.", &["wait", "no", "was", "the", "year"]),
        ("", &[]),
        (" \t\n\r\n ", &[]),
        ("one two\r\nthree\r\n\r\nfour", &["one", "two", "three", "four"]),
        ("\u{1F600} Caf\u{e9} na\u{ef}ve", &["caf\u{e9}", "na\u{ef}ve"]),
        ("...!?", &[]),
    ];
    for (text, expected) in cases {
        assert_eq!(words(text), *expected, "{text:?}");
    }
}

#[test]
fn spans_slice_cleanly_on_multibyte_and_crlf_input() {
    let text =
        "\u{1F600} Caf\u{e9} na\u{ef}ve. \u{4f60}\u{597d} world!\r\n\r\ne\u{301}t\u{e9} \u{201c}quoted\u{201d} end";
    let doc = plain(text);
    let mut previous_end = 0;
    for sentence in doc.sentences() {
        assert!(sentence.span.start >= previous_end, "sentences overlap at {:?}", sentence.span);
        assert!(text.is_char_boundary(sentence.span.start) && text.is_char_boundary(sentence.span.end));
        previous_end = sentence.span.end;
        for word in &sentence.words {
            assert!(sentence.span.contains(word.span));
            assert!(!doc.text(word.span).is_empty());
        }
    }
    assert!(doc.word_count() > 0);
}

#[test]
#[cfg(feature = "graph")]
fn quoted_dialogue_is_detected_across_paragraphs() {
    let doc = plain("\u{201c}One two\n\n\u{201c}Three.\u{201d} Four.");
    let spoken: Vec<&str> = doc.words().filter(|w| doc.in_dialogue(w.span)).map(|w| w.lower.as_str()).collect();
    assert_eq!(spoken, ["one", "two", "three"]);
}

#[test]
fn sentence_boundaries() {
    let cases: &[(&str, &[&str])] = &[
        (
            "Mr. Hale met Dr. Ames in the U.S. Army. J. R. R. Tolkien wrote it at 5 p.m. on Friday. Done.",
            &["Mr. Hale met Dr. Ames in the U.S. Army.", "J. R. R. Tolkien wrote it at 5 p.m. on Friday.", "Done."],
        ),
        (
            "\u{201c}Why?\u{201d} she asked. \u{201c}Because.\u{201d} He left.",
            &["\u{201c}Why?\u{201d} she asked.", "\u{201c}Because.\u{201d}", "He left."],
        ),
        ("It was late... and cold... Then it ended.", &["It was late... and cold...", "Then it ended."]),
        ("No terminal punctuation", &["No terminal punctuation"]),
        ("", &[]),
        ("   \n\n  ", &[]),
    ];
    for (text, expected) in cases {
        assert_eq!(sentences(text), *expected, "{text:?}");
    }
}

#[test]
fn markdown_markup_is_ignored_but_offsets_survive() {
    let src = "---\ntitle: x\n---\n# Heading\n\nShe saw *it*. `code here` Then [a link](http://x.y) ended.\n\n```\nnot prose.\n```\n";
    let doc = Document::parse("t.md", src, Format::Markdown);
    let got: Vec<&str> = doc.sentences().map(|s| doc.text(s.span)).collect();
    assert_eq!(got, ["She saw *it*.", "Then [a link](http://x.y) ended."]);
    assert_eq!(doc.headings[0].title, "Heading");
    assert_eq!(doc.word_count(), 7);
}

#[test]
fn markdown_lines_may_hold_several_comments() {
    let cases = [
        ("She ran. <!-- one --> He hid. <!-- two --> They won.", "She ran. He hid. They won."),
        ("She ran. <!-- one\nstill --> He hid. <!-- two\nstill --> They won.", "She ran. He hid. They won."),
    ];
    for (source, expected) in cases {
        let doc = Document::parse("t.md", source, Format::Markdown);
        assert_eq!(doc.prose.split_whitespace().collect::<Vec<_>>().join(" "), expected, "{source:?}");
    }
}

#[test]
fn repeated_markup_does_not_slow_parsing() {
    // Searching the rest of the text from every opening would take minutes here.
    let markdown = ["[", "[^", "![", "[a](", "[a][", "<a "].map(|markup| (markup, Format::Markdown));
    let fountain = ["[[a\n\n", "[[a]] "].map(|markup| (markup, Format::Fountain));
    for (markup, format) in markdown.into_iter().chain(fountain) {
        let source = markup.repeat(2_000_000 / markup.len());
        assert_eq!(Document::mechanical("t", source.as_str(), format).source.len(), source.len());
    }
}

#[test]
fn passive_detection() {
    let cases: &[(&str, &[&str])] = &[
        ("The ball was thrown by John.", &["was thrown by"]),
        ("She was quickly forgotten.", &["was quickly forgotten"]),
        ("The window had been broken.", &["been broken"]),
        ("John threw the ball. She forgot quickly.", &[]),
        ("I am happy. They were here.", &[]),
        ("Mara was tired after the journey.", &[]),
        ("Mara was tired by the journey.", &["was tired by"]),
        ("", &[]),
        ("was", &[]),
        ("The window had been", &[]),
    ];
    for (text, expected) in cases {
        assert_eq!(passive_messages(text), *expected, "{text:?}");
    }
}

#[test]
fn repeats_drop_phrases_covered_by_a_longer_repeat_unless_independently_frequent() {
    let covered = "the dark forest at midnight. the dark forest at midnight. the dark forest at midnight.";
    let found = phrases(covered, 2, 4, 2);
    assert!(found.contains(&"the dark forest at".to_string()));
    assert!(!found.contains(&"dark forest".to_string()));

    let independent = "the dark forest at midnight. the dark forest at midnight. \
                       a dark forest loomed. another dark forest appeared.";
    assert!(phrases(independent, 2, 4, 2).contains(&"dark forest".to_string()));
}

#[test]
fn repeats_respect_the_min_count_boundary() {
    let sentence = "the dark forest at midnight.";
    for (copies, min_count, reported) in [(1, 2, false), (2, 2, true), (3, 2, true), (2, 3, false), (3, 3, true)] {
        let text = vec![sentence; copies].join(" ");
        assert_eq!(!phrases(&text, 2, 4, min_count).is_empty(), reported, "{copies} copies, min_count {min_count}");
    }
}

#[test]
fn repeats_with_empty_or_inverted_ranges_report_nothing() {
    assert!(phrases("", 2, 4, 2).is_empty());
    assert!(phrases("   ", 2, 4, 2).is_empty());
    let text = "the dark forest at midnight. the dark forest at midnight.";
    assert!(phrases(text, 0, 4, 2).is_empty());
    assert!(phrases(text, 5, 4, 2).is_empty());
}

#[test]
fn word_diff_counts_and_kinds() {
    let identical = word_diff("the quick brown fox", "the quick brown fox");
    assert_eq!((identical.added, identical.removed), (0, 0));

    let inserted = word_diff("the quick fox", "the quick brown fox");
    assert_eq!((inserted.added, inserted.removed), (1, 0));
    assert_eq!(changed(&inserted, ChangeKind::Insert), ["brown"]);

    let removed = word_diff("the quick brown fox", "the quick fox");
    assert_eq!((removed.added, removed.removed), (0, 1));
    assert_eq!(changed(&removed, ChangeKind::Delete), ["brown"]);

    let punctuated = word_diff("She said hello.", "She said hello, warmly.");
    assert_eq!((punctuated.added, punctuated.removed), (2, 1));
    assert_eq!(changed(&punctuated, ChangeKind::Delete), ["hello."]);
}

#[test]
fn word_diff_edges() {
    let both_empty = word_diff("", "");
    assert!(both_empty.changes.is_empty());

    let from_empty = word_diff("", "new text");
    assert_eq!((from_empty.added, from_empty.removed), (2, 0));

    let to_empty = word_diff("old text", "");
    assert_eq!((to_empty.added, to_empty.removed), (0, 2));

    let spacing = word_diff("a  b\n\tc", "a b c");
    assert_eq!((spacing.added, spacing.removed), (0, 0));

    let unicode = word_diff("caf\u{e9} \u{1F600}", "caf\u{e9} \u{4f60}\u{597d}");
    assert_eq!(changed(&unicode, ChangeKind::Insert), ["\u{4f60}\u{597d}"]);
    assert_eq!(changed(&unicode, ChangeKind::Delete), ["\u{1F600}"]);
}
