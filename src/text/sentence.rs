use std::sync::Arc;

use super::abbreviations::is_abbreviation;
use super::normalize::fold;
use super::tokenize;
use crate::document::Sentence;
use crate::span::Span;

fn is_terminal(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '…' | '‽' | '。' | '！' | '？' | '．' | '︒' | '︕' | '︖' | '؟' | '।' | '॥')
}

/// Terminals of scripts written without spaces between sentences.
fn is_ideographic_terminal(c: char) -> bool {
    matches!(c, '。' | '！' | '？' | '．' | '︒' | '︕' | '︖')
}

fn is_closer(c: char) -> bool {
    matches!(c, '"' | '\'' | '”' | '’' | ')' | ']' | '»' | '«' | '›' | '」' | '』' | '）' | '】' | '*' | '_')
}

fn is_opener(c: char) -> bool {
    matches!(c, '"' | '\'' | '“' | '‘' | '(' | '[' | '«' | '¿' | '¡' | '„' | '‚' | '「' | '『' | '‹' | '»')
}

/// Splits a paragraph into sentences.
///
/// A boundary needs terminal punctuation, optional closing quotes, whitespace, and then a capital, caseless
/// letter, digit, or opening quote; ideographic terminals need no whitespace. Lowercase continuations
/// (`"Why?" she asked.`) and abbreviations (`Mr.`, `U.S.`, initials) do not end a sentence. Words that also abbreviate
/// something (`no`, `sun`, `I`) do, unless what is around them shows the abbreviation.
pub fn split(text: &str, para: Span) -> Vec<Sentence> {
    split_with(text, para, |span, _| Arc::new(fold(span.slice(text))))
}

/// `split`, with the folded text of each word from `fold`, as in [`tokenize::words_with`].
pub(crate) fn split_with(text: &str, para: Span, mut fold: impl FnMut(Span, usize) -> Arc<String>) -> Vec<Sentence> {
    let s = para.slice(text);
    let mut sentences = Vec::new();
    let mut spans = Vec::new();
    let mut start = 0;
    let mut push = |a, b| {
        let piece: &str = &s[a..b];
        let lead = piece.len() - piece.trim_start().len();
        let span = Span::new(para.start + a + lead, para.start + a + piece.trim_end().len());
        let words = tokenize::words_with(text, span, &mut spans, &mut fold);
        if !words.is_empty() {
            sentences.push(Sentence { span, words });
        }
    };

    let mut from = 0;
    while let Some((position, c)) =
        super::find(s, from, |b| matches!(b, b'.' | b'!' | b'?' | 0xE0 | 0xE2 | 0xE3 | 0xEF | 0xD8), is_terminal)
    {
        let after = position + c.len_utf8();
        let rest = closed(s[after..].trim_start_matches(is_terminal));
        let end = s.len() - rest.len();
        let following = rest.trim_start();
        let next_start = s.len() - following.len();
        let Some(next) = following.chars().next() else { break };
        from = next_start;
        // A full-width full stop between digits is a decimal point, as in ３．１４.
        if c == '．' && after == next_start && s[..position].ends_with(char::is_numeric) && next.is_numeric() {
            continue;
        }
        let spaceless = s[position..end].contains(is_ideographic_terminal);
        if next_start == end && !spaceless {
            continue;
        }
        let caseless = next.is_alphabetic() && !next.is_uppercase() && !next.is_lowercase();
        let capital = spaceless || caseless || next.is_uppercase() || next.is_ascii_digit() || is_opener(next);
        let abbreviated = c == '.' && after == end && abbreviates(&s[..position], following);
        if capital && !abbreviated {
            push(start, end);
            start = next_start;
        }
    }
    push(start, s.len());
    sentences
}

/// What follows the closing marks after a terminal. French typography spaces a closing guillemet, as in
/// `« Oui ! » dit-il.`; a guillemet before a letter opens the next quote instead, as German `»Komm«` does.
fn closed(rest: &str) -> &str {
    let rest = rest.trim_start_matches(is_closer);
    let spaced = rest.trim_start_matches([' ', '\u{A0}', '\u{2009}', '\u{202F}']);
    match spaced.strip_prefix(['»', '›']) {
        Some(tail) if !tail.starts_with(char::is_alphanumeric) => tail.trim_start_matches(is_closer),
        _ => rest,
    }
}

/// Whether the full stop between `before` and `following` belongs to an abbreviation.
fn abbreviates(before: &str, following: &str) -> bool {
    let token = last_token(before);
    let word = token.trim_start_matches(|c: char| !c.is_alphanumeric());
    match word {
        // "said I. He left" ends a sentence; "Alfred I. Dupont" and "I. M. Pei" do not.
        "I" => {
            let mut next = following.chars();
            last_token(before[..before.len() - token.len()].trim_end()).starts_with(char::is_uppercase)
                || next.next().is_some_and(char::is_uppercase) && next.next() == Some('.')
        }
        "No" | "no" | "Nos" | "nos" | "Fig" | "fig" => following.starts_with(|c: char| c.is_ascii_digit()),
        // Days and months only with their capital.
        "sun" | "sat" | "wed" | "mar" => false,
        _ => is_abbreviation(token),
    }
}

fn last_token(text: &str) -> &str {
    text.rsplit(char::is_whitespace).next().unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sentences(text: &str) -> Vec<&str> {
        split(text, Span::new(0, text.len())).iter().map(|s| s.span.slice(text)).collect()
    }

    #[test]
    fn words_that_also_abbreviate_end_a_sentence_unless_used_as_abbreviations() {
        for two in [
            "“No. The door is shut.”",
            "She said no. He left.",
            "Rain, frost, and sun. He travelled on.",
            "There he sat. Nobody spoke.",
            "“So am I. The road is long.”",
            "Down cellar went I. The butter was there.",
        ] {
            assert_eq!(sentences(two).len(), 2, "{two}");
        }
        for one in [
            "He lived at No. 10 for years.",
            "See Fig. 3 for the plan.",
            "It opens Sun. Morning only.",
            "Alfred I. Dupont built it.",
            "The architect I. M. Pei drew it.",
            "Mr. Utterson called on Dr. Jekyll.",
        ] {
            assert_eq!(sentences(one).len(), 1, "{one}");
        }
    }

    #[test]
    fn scripts_without_capitals_or_spaces_split() {
        for (text, count) in [
            ("今日は晴れです。明日は雨です。", 2),
            ("他说：「好。」然后走了。", 2),
            ("你好！你好吗？很好．再见", 4),
            ("竖排︒下一句︕再一句︖末", 4),
            ("هل أنت بخير؟ نعم أنا بخير.", 2),
            ("वह घर गया। फिर वह लौटा॥ अंत", 3),
            ("그는 갔다. 그리고 왔다.", 2),
            ("שלום. מה שלומך.", 2),
            ("Er sagte: „Komm. Bitte.” Dann ging er.", 3),
            ("« Oui. » Il part.", 2),
            ("« Oui\u{202F}! » dit-il. Elle rit.", 2),
            ("Er ging. »Komm«, sagte sie.", 2),
            ("»Komm.« Dann ging er.", 2),
            ("円周率は３．１４です。次の文。", 2),
        ] {
            assert_eq!(sentences(text).len(), count, "{text}");
        }
        // Cased scripts keep their lowercase rule, and a bare mid-word full stop never splits.
        for one in ["He left. then she came.", "Version 3.14 shipped.", "see www.example.com now"] {
            assert_eq!(sentences(one).len(), 1, "{one}");
        }
    }
}
