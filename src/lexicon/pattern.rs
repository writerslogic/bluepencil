//! Phrase patterns: literal words plus pronoun slots, verb inflections, filler and pauses.
//!
//! | Syntax | Matches |
//! | --- | --- |
//! | `{poss}` `{subj}` `{obj}` `{refl}` | a pronoun of that kind |
//! | `{whose}` | a possessive pronoun, `the`, or a possessive noun (`Mara's`) |
//! | `{a\|b c\|}` | any alternative; an empty one makes the slot optional |
//! | `{a}` | `a` or `an`, and at most one word after it (`a very`) |
//! | `{send}` | a verb in every form: `send`, `sends`, `sent`, `sending` |
//! | `{verb:send\|verb:go cold}` | the same within alternatives |
//! | `shivers?` | the last letter is optional |
//! | `...` `...2` | up to three (or the given number of) intervening words |
//! | `,` | an optional comma, dash, or ellipsis |
//!
//! Text and patterns are compared case-folded, with typographic apostrophes and hyphens
//! normalized and any whitespace, including line breaks, between words. A match starts and ends
//! on whole words.

use crate::span::Span;
use crate::text::normalize::{PADS, fold_char};

const POSSESSIVE: &[&str] = &["my", "your", "his", "her", "its", "our", "their"];
const SUBJECT: &[&str] = &["i", "you", "he", "she", "it", "we", "they"];
const OBJECT: &[&str] = &["me", "you", "him", "her", "it", "them", "us"];
const REFLEXIVE: &[&str] =
    &["myself", "yourself", "himself", "herself", "itself", "ourselves", "yourselves", "themselves", "themself"];
const MAX_ALTERNATIVES: usize = 64;
const MAX_FILLERS: usize = 3;
const DEFAULT_FILLER: usize = 3;
const MAX_FILLER: usize = 5;

/// Base, past and participle of verbs whose forms the spelling rules cannot derive.
const IRREGULAR: &[(&str, &str, &str)] = &[
    ("bear", "bore", "borne"),
    ("beat", "beat", "beaten"),
    ("begin", "began", "begun"),
    ("bend", "bent", "bent"),
    ("bite", "bit", "bitten"),
    ("bleed", "bled", "bled"),
    ("blow", "blew", "blown"),
    ("break", "broke", "broken"),
    ("bring", "brought", "brought"),
    ("build", "built", "built"),
    ("burst", "burst", "burst"),
    ("buy", "bought", "bought"),
    ("catch", "caught", "caught"),
    ("come", "came", "come"),
    ("cost", "cost", "cost"),
    ("cut", "cut", "cut"),
    ("dig", "dug", "dug"),
    ("do", "did", "done"),
    ("draw", "drew", "drawn"),
    ("drink", "drank", "drunk"),
    ("drive", "drove", "driven"),
    ("eat", "ate", "eaten"),
    ("fall", "fell", "fallen"),
    ("feel", "felt", "felt"),
    ("fight", "fought", "fought"),
    ("find", "found", "found"),
    ("fit", "fit", "fitted"),
    ("fly", "flew", "flown"),
    ("freeze", "froze", "frozen"),
    ("get", "got", "gotten"),
    ("give", "gave", "given"),
    ("go", "went", "gone"),
    ("grow", "grew", "grown"),
    ("hang", "hung", "hung"),
    ("have", "had", "had"),
    ("hear", "heard", "heard"),
    ("hit", "hit", "hit"),
    ("hold", "held", "held"),
    ("keep", "kept", "kept"),
    ("kneel", "knelt", "knelt"),
    ("know", "knew", "known"),
    ("lead", "led", "led"),
    ("leap", "leapt", "leaped"),
    ("leave", "left", "left"),
    ("let", "let", "let"),
    ("lose", "lost", "lost"),
    ("make", "made", "made"),
    ("meet", "met", "met"),
    ("pay", "paid", "paid"),
    ("put", "put", "put"),
    ("quit", "quit", "quit"),
    ("read", "read", "read"),
    ("ride", "rode", "ridden"),
    ("ring", "rang", "rung"),
    ("rise", "rose", "risen"),
    ("run", "ran", "run"),
    ("say", "said", "said"),
    ("see", "saw", "seen"),
    ("send", "sent", "sent"),
    ("set", "set", "set"),
    ("shake", "shook", "shaken"),
    ("shed", "shed", "shed"),
    ("shoot", "shot", "shot"),
    ("sing", "sang", "sung"),
    ("sink", "sank", "sunk"),
    ("sit", "sat", "sat"),
    ("sleep", "slept", "slept"),
    ("speak", "spoke", "spoken"),
    ("spill", "spilt", "spilled"),
    ("spit", "spat", "spat"),
    ("split", "split", "split"),
    ("stand", "stood", "stood"),
    ("steal", "stole", "stolen"),
    ("stick", "stuck", "stuck"),
    ("sweep", "swept", "swept"),
    ("swim", "swam", "swum"),
    ("take", "took", "taken"),
    ("teach", "taught", "taught"),
    ("tell", "told", "told"),
    ("think", "thought", "thought"),
    ("throw", "threw", "thrown"),
    ("wake", "woke", "woken"),
    ("wear", "wore", "worn"),
    ("weave", "wove", "woven"),
    ("win", "won", "won"),
    ("write", "wrote", "written"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Node {
    Word(String),
    /// One of several fixed word sequences.
    Words(Vec<Vec<String>>),
    Whose,
    Filler(usize),
    Pause,
    /// Punctuation that must be there, from a phrase taken literally.
    Mark(char),
}

/// A compiled phrase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pattern {
    pub source: String,
    nodes: Vec<Node>,
}

/// Why a phrase entry could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternError {
    pub pattern: String,
    pub reason: &'static str,
}

impl std::fmt::Display for PatternError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid phrase `{}`: {}", self.pattern, self.reason)
    }
}

impl std::error::Error for PatternError {}

/// Folds case, apostrophes, hyphens and whitespace so equal phrases have equal text.
pub(crate) fn normalize(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    let mut space = false;
    let mut push = |c: char| {
        if c.is_whitespace() {
            space = !folded.is_empty();
        } else {
            if std::mem::take(&mut space) {
                folded.push(' ');
            }
            folded.push(c);
        }
    };
    for c in text.chars() {
        if c.is_ascii() { push(c.to_ascii_lowercase()) } else { fold_char(c).for_each(&mut push) }
    }
    folded
}

impl Pattern {
    pub fn parse(entry: &str) -> Result<Self, PatternError> {
        let source = normalize(entry);
        let nodes = parse(&source).map_err(|reason| PatternError { pattern: source.clone(), reason })?;
        Ok(Self { source, nodes })
    }

    /// Takes an entry as it is written, with no special characters. Punctuation before the first word
    /// is dropped, and spacing, hyphens and apostrophes count for no more than in a pattern.
    pub fn literal(entry: &str) -> Result<Self, PatternError> {
        let source = normalize(entry);
        let mut nodes = Vec::new();
        let mut rest = &source[source.find(char::is_alphanumeric).unwrap_or(source.len())..];
        while let Some(c) = rest.chars().next() {
            let length = if c.is_alphanumeric() {
                let end = word_end(rest);
                nodes.push(Node::Word(rest[..end].to_owned()));
                end
            } else if let Some((mark, length)) = mark(rest) {
                nodes.push(Node::Mark(mark));
                length
            } else {
                c.len_utf8()
            };
            rest = &rest[length..];
        }
        if nodes.is_empty() {
            return Err(PatternError { pattern: source, reason: "a phrase needs a word" });
        }
        Ok(Self { source, nodes })
    }

    /// One of the words that can begin a match.
    pub fn first(&self) -> &str {
        match self.nodes.first() {
            Some(Node::Word(word)) => word,
            Some(Node::Words(alternatives)) => &alternatives[0][0],
            _ => unreachable!("patterns start with a word"),
        }
    }

    pub fn openings(&self, mut add: impl FnMut(&str)) {
        match self.nodes.first() {
            Some(Node::Word(word)) => add(word),
            Some(Node::Words(alternatives)) => {
                for words in alternatives {
                    add(&words[0]);
                }
            }
            _ => unreachable!("patterns start with a word"),
        }
    }

    /// An optional or unconstrained second word accepts any continuation, including the end of the sentence.
    fn any_second<'a>(&'a self, first: &str, mut accept: impl FnMut(&'a str) -> bool) -> bool {
        let mut follows = |inside: Option<&'a String>| {
            if let Some(word) = inside {
                return accept(word);
            }
            match self.nodes.get(1) {
                Some(Node::Word(word)) => accept(word),
                Some(Node::Words(words)) => words.iter().any(|words| words.first().is_none_or(|word| accept(word))),
                _ => true,
            }
        };
        match self.nodes.first() {
            Some(Node::Words(alternatives)) => {
                alternatives.iter().any(|words| words[0] == first && follows(words.get(1)))
            }
            _ => follows(None),
        }
    }

    pub fn continues(&self, first: &str, next: &str) -> bool {
        self.any_second(first, |word| word == next)
    }

    /// After a one-word filler, the literal can also match the second word itself.
    pub fn required_third(&self, second: &str) -> Option<&str> {
        match self.nodes.as_slice() {
            [Node::Word(_), Node::Word(_), Node::Word(word), ..] => Some(word),
            [Node::Word(_), Node::Filler(1), Node::Word(word), ..] if word != second => Some(word),
            _ => None,
        }
    }

    /// The complete set of required continuations, or none when the first word alone must be indexed.
    pub fn second_words(&self, first: &str) -> Option<Vec<&str>> {
        let mut words = Vec::new();
        let open = self.any_second(first, |word| {
            words.push(word);
            false
        });
        (!open).then_some(words)
    }

    /// End of the longest match starting exactly at `start`, within `limit`.
    pub fn match_end(&self, prose: &str, start: usize, limit: usize) -> Option<usize> {
        let end = advance(&self.nodes, Text { prose, limit }, start, false)?;
        // "the cutting edge-case" is not "the cutting edge": a compound is one word.
        let mut rest = prose[end..limit].chars();
        let compound = rest.next().is_some_and(is_hyphen) && rest.next().is_some_and(char::is_alphanumeric);
        (!compound).then_some(end)
    }
}

fn parse(source: &str) -> Result<Vec<Node>, &'static str> {
    let mut nodes = Vec::new();
    let mut rest = source;
    while let Some(c) = rest.chars().next() {
        if let Some(body) = rest.strip_prefix('{') {
            let (group, tail) = body.split_once('}').ok_or("a `{` is never closed")?;
            if group.contains('{') {
                return Err("slots cannot be nested");
            }
            if tail.starts_with(|c: char| c.is_alphanumeric() || c == '{') {
                return Err("a slot must be a whole word; use `{refl}` for -self forms");
            }
            if group == "a" {
                nodes.extend([Node::Words(vec![vec!["a".into()], vec!["an".into()]]), Node::Filler(1)]);
            } else {
                nodes.push(slot(group)?);
            }
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix("...").or_else(|| rest.strip_prefix('…')) {
            let digits = tail.len() - tail.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            let count = if digits == 0 { DEFAULT_FILLER } else { tail[..digits].parse().unwrap_or(usize::MAX) };
            if !(1..=MAX_FILLER).contains(&count) {
                return Err("filler must allow between 1 and 5 words");
            }
            nodes.push(Node::Filler(count));
            rest = &tail[digits..];
        } else if matches!(c, ',' | ';' | ':' | '–' | '—') {
            nodes.push(Node::Pause);
            rest = &rest[c.len_utf8()..];
        } else if c.is_alphanumeric() {
            let end = word_end(rest);
            let word = &rest[..end];
            rest = &rest[end..];
            if let Some(tail) = rest.strip_prefix('?') {
                let cut = word.char_indices().next_back().map_or(0, |(i, _)| i);
                if cut == 0 {
                    return Err("`?` needs a word of at least two letters");
                }
                nodes.push(Node::Words(vec![vec![word.to_owned()], vec![word[..cut].to_owned()]]));
                rest = tail;
            } else if rest.starts_with('{') {
                return Err("a slot must be a whole word");
            } else {
                nodes.push(Node::Word(word.to_owned()));
            }
        } else if c == '}' || c == '|' {
            return Err("a `}` or `|` is outside a slot");
        } else {
            rest = &rest[c.len_utf8()..];
        }
    }
    let open = |node: Option<&Node>| matches!(node, None | Some(Node::Filler(_) | Node::Pause));
    match nodes.first() {
        Some(Node::Word(_)) => {}
        Some(Node::Words(first)) if first.iter().all(|words| !words.is_empty()) => {}
        _ => return Err("a phrase must begin with a word"),
    }
    if open(nodes.last()) {
        return Err("a phrase cannot end with filler or a pause");
    }
    if nodes.iter().filter(|node| matches!(node, Node::Filler(_))).count() > MAX_FILLERS {
        return Err("a phrase can hold at most three fillers");
    }
    Ok(nodes)
}

fn slot(group: &str) -> Result<Node, &'static str> {
    let single = |words: &[&str]| Node::Words(words.iter().map(|w| vec![(*w).to_owned()]).collect());
    match group {
        "poss" => return Ok(single(POSSESSIVE)),
        "subj" => return Ok(single(SUBJECT)),
        "obj" => return Ok(single(OBJECT)),
        "refl" => return Ok(single(REFLEXIVE)),
        "whose" => return Ok(Node::Whose),
        // A lone word would be pointless as an alternative, so it stands for a verb.
        _ if !group.is_empty() && group.chars().all(char::is_alphabetic) => {
            return Ok(Node::Words(inflections(group).into_iter().map(|form| vec![form]).collect()));
        }
        _ => {}
    }
    let mut alternatives: Vec<Vec<String>> = Vec::new();
    for item in group.split('|').map(str::trim) {
        if let Some(phrase) = item.strip_prefix("verb:") {
            let mut words = split_words(phrase).into_iter();
            let verb = words.next().ok_or("`verb:` needs a verb")?;
            let tail: Vec<String> = words.collect();
            alternatives
                .extend(inflections(&verb).into_iter().map(|form| std::iter::once(form).chain(tail.clone()).collect()));
        } else {
            alternatives.push(split_words(item));
        }
    }
    if alternatives.iter().all(Vec::is_empty) {
        return Err("a slot is empty");
    }
    if alternatives.len() > MAX_ALTERNATIVES {
        return Err("a slot has too many alternatives");
    }
    Ok(Node::Words(alternatives))
}

fn split_words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(char::is_alphanumeric) {
        let end = start + word_end(&rest[start..]);
        out.push(rest[start..end].to_owned());
        rest = &rest[end..];
    }
    out
}

/// Every form of an English verb given its base, regular unless listed in [`IRREGULAR`].
pub(crate) fn inflections(base: &str) -> Vec<String> {
    if base == "be" {
        return ["be", "am", "is", "are", "was", "were", "been", "being"].map(str::to_owned).to_vec();
    }
    let chars: Vec<char> = base.chars().collect();
    let vowel = |c: &char| "aeiou".contains(*c);
    let last = chars.last().copied().unwrap_or_default();
    let consonant_y = last == 'y' && chars.len() > 1 && !vowel(&chars[chars.len() - 2]);
    let vowel_groups = chars.iter().enumerate().filter(|&(i, c)| vowel(c) && (i == 0 || !vowel(&chars[i - 1]))).count();
    // "grin" doubles, "heat" and "open" do not.
    let doubles = chars.len() > 2
        && vowel_groups == 1
        && !vowel(&last)
        && !matches!(last, 'w'..='y')
        && vowel(&chars[chars.len() - 2])
        && !(vowel(&chars[chars.len() - 3])
            && !(chars[chars.len() - 3] == 'u' && chars.len() > 3 && chars[chars.len() - 4] == 'q'));
    let third = match base {
        "have" => "has".to_owned(),
        _ if consonant_y => format!("{}ies", &base[..base.len() - 1]),
        _ if ["s", "x", "z", "ch", "sh", "o"].iter().any(|end| base.ends_with(end)) => format!("{base}es"),
        _ => format!("{base}s"),
    };
    let doubled = if doubles { format!("{base}{last}") } else { base.to_owned() };
    let gerund = if let Some(stem) = base.strip_suffix("ie") {
        format!("{stem}ying")
    } else if last == 'e' && !["ee", "oe", "ye"].iter().any(|end| base.ends_with(end)) {
        format!("{}ing", &base[..base.len() - 1])
    } else {
        format!("{doubled}ing")
    };
    let past = match last {
        'e' => format!("{base}d"),
        _ if consonant_y => format!("{}ied", &base[..base.len() - 1]),
        _ => format!("{doubled}ed"),
    };
    let mut forms = vec![base.to_owned(), third, gerund];
    match IRREGULAR.binary_search_by_key(&base, |entry| entry.0) {
        Ok(i) => forms.extend([IRREGULAR[i].1.to_owned(), IRREGULAR[i].2.to_owned()]),
        Err(_) => forms.push(past),
    }
    for at in (1..forms.len()).rev() {
        if forms[..at].contains(&forms[at]) {
            forms.remove(at);
        }
    }
    forms
}

#[derive(Clone, Copy)]
struct Text<'a> {
    prose: &'a str,
    limit: usize,
}

struct Token<'a> {
    text: &'a str,
    end: usize,
    /// The separator before this word holds a comma, dash or ellipsis.
    paused: bool,
}

impl<'a> Text<'a> {
    /// The word after `from`, unless something other than spacing, a hyphen or a pause intervenes.
    fn next(self, from: usize) -> Option<Token<'a>> {
        let rest = self.prose.get(from..self.limit)?;
        let mut paused = false;
        for (i, c) in rest.char_indices() {
            if c.is_alphanumeric() {
                // Two words never touch; only the first word of a phrase has no separator.
                let end = i + word_end(&rest[i..]);
                return Some(Token { text: &rest[i..end], end: from + end, paused });
            }
            match c {
                ',' | ';' | ':' | '–' | '—' | '―' | '…' => paused = true,
                '.' if rest[i..].starts_with("...") || paused => paused = true,
                _ if c.is_whitespace() || is_hyphen(c) || is_apostrophe(c) || matches!(c, '/' | '_' | '*') => {}
                _ => return None,
            }
        }
        None
    }
}

fn advance(nodes: &[Node], text: Text<'_>, from: usize, pause: bool) -> Option<usize> {
    let Some((node, rest)) = nodes.split_first() else { return Some(from) };
    let allowed = |token: &Token<'_>, pause: bool| pause || !token.paused;
    match node {
        Node::Pause => advance(rest, text, from, true),
        Node::Mark(expected) => {
            let after = text.prose.get(from..text.limit)?;
            let skipped =
                after.trim_start_matches(|c: char| c.is_whitespace() || is_apostrophe(c) || PADS.contains(&c));
            let (found, length) = mark(skipped)?;
            let end = text.limit - skipped.len() + length;
            if found == *expected { advance(rest, text, end, false) } else { None }
        }
        Node::Filler(max) => {
            let mut at = from;
            let mut open = pause;
            for used in 0..=*max {
                if let Some(end) = advance(rest, text, at, open) {
                    return Some(end);
                }
                if used < *max {
                    let token = text.next(at).filter(|token| allowed(token, open))?;
                    at = token.end;
                    open = false;
                }
            }
            None
        }
        Node::Whose => {
            let token = text.next(from).filter(|token| allowed(token, pause))?;
            let pronoun = POSSESSIVE.iter().any(|word| folds_to(token.text, word)) || folds_to(token.text, "the");
            let after = text.prose[token.end..text.limit].chars().next();
            let possessive = token
                .text
                .char_indices()
                .rev()
                .nth(1)
                .is_some_and(|(i, c)| is_apostrophe(c) && token.text[i + c.len_utf8()..].eq_ignore_ascii_case("s"))
                || token.text.ends_with(['s', 'S']) && after.is_some_and(is_apostrophe);
            if pronoun || possessive { advance(rest, text, token.end, false) } else { None }
        }
        Node::Word(word) => {
            let token = text.next(from).filter(|token| allowed(token, pause) && folds_to(token.text, word))?;
            advance(rest, text, token.end, false)
        }
        Node::Words(alternatives) => alternatives
            .iter()
            .filter_map(|words| {
                let mut at = from;
                let mut open = pause;
                for word in words {
                    let token = text.next(at).filter(|token| allowed(token, open) && folds_to(token.text, word))?;
                    at = token.end;
                    open = false;
                }
                advance(rest, text, at, open)
            })
            .max(),
    }
}

fn folds_to(text: &str, word: &str) -> bool {
    text.chars().filter(|c| !PADS.contains(c)).flat_map(fold_char).eq(word.chars())
}

/// Document tokens omit standalone digits and can split a pattern word, for example at a Han character.
pub(crate) fn next_word_end(prose: &str, from: usize, limit: usize, next: Span, key: &str) -> Option<usize> {
    if &prose[from..next.start] == " "
        && next.slice(prose).is_ascii()
        && (next.end == limit || matches!(prose.as_bytes()[next.end], b' ' | b'.' | b',' | b'!' | b'?' | b'\n'))
    {
        return Some(next.start + key.len());
    }
    let word = Text { prose, limit }.next(from)?;
    (word.end <= next.end && folds_to(word.text, key)).then_some(word.end)
}

/// Length of the word at the start of `text`: letters, digits, and apostrophes between them.
fn word_end(text: &str) -> usize {
    let plain = |text: &str| text.bytes().take_while(u8::is_ascii_alphanumeric).count();
    let mut end = plain(text);
    while let Some(c) = text[end..].chars().next() {
        let after = end + c.len_utf8();
        let joins = is_apostrophe(c) && text[after..].starts_with(char::is_alphanumeric);
        if !(c.is_alphanumeric() || ('\u{300}'..='\u{36f}').contains(&c) || joins) {
            break;
        }
        end = after + plain(&text[after..]);
    }
    end
}

/// The punctuation at the start of `text`, with typographic forms made equal, and its length.
fn mark(text: &str) -> Option<(char, usize)> {
    let c = text.chars().next()?;
    let hyphens = text.len() - text.trim_start_matches('-').len();
    match c {
        '-' if hyphens > 1 => Some(('—', hyphens)),
        '.' if text.starts_with("...") => Some(('…', 3)),
        _ if c.is_alphanumeric() || c.is_whitespace() || is_hyphen(c) || is_apostrophe(c) => None,
        '–' | '―' => Some(('—', c.len_utf8())),
        '“' | '”' | '„' | '«' | '»' => Some(('"', c.len_utf8())),
        _ => Some((c, c.len_utf8())),
    }
}

fn is_apostrophe(c: char) -> bool {
    matches!(c, '\'' | '\u{2019}' | '\u{2018}' | '\u{02BC}')
}

fn is_hyphen(c: char) -> bool {
    matches!(c, '-' | '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2212}')
}

/// The index key of a document word: its first hyphenated part without markers or quotes.
pub(crate) fn key_range(lower: &str) -> std::ops::Range<usize> {
    let word = lower.trim_start_matches(|c: char| !c.is_alphanumeric());
    let start = lower.len() - word.len();
    start..start + word_end(word)
}

pub(crate) fn matched_text(prose: &str, span: Span) -> String {
    normalize(&span.slice(prose).replace(['_', '*'], ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit<'a>(pattern: &str, text: &'a str) -> Option<&'a str> {
        let pattern = Pattern::parse(pattern).unwrap();
        (0..text.len())
            .filter(|&i| text.is_char_boundary(i) && !text[..i].ends_with(|c: char| c.is_alphanumeric()))
            .find_map(|i| {
                let token = Text { prose: text, limit: text.len() }.next(i)?;
                let start = token.end - token.text.len();
                pattern.match_end(text, start, text.len()).map(|end| &text[start..end])
            })
    }

    #[test]
    fn a_literal_phrase_gives_no_character_a_special_meaning() {
        fn matches<'a>(phrase: &str, prose: &'a str) -> Option<&'a str> {
            let pattern = Pattern::literal(phrase).unwrap();
            let start = prose.find(char::is_alphanumeric).unwrap();
            pattern.match_end(prose, start, prose.len()).map(|end| &prose[start..end])
        }
        for (phrase, prose, expected) in [
            ("really?", "Really? Yes", Some("Really?")),
            ("really?", "Really good", None),
            ("really?", "reall", None),
            ("well...", "Well… no", Some("Well…")),
            ("well...", "Well of course not", None),
            ("well, actually", "Well, actually", Some("Well, actually")),
            ("well, actually", "Well actually", None),
            ("wait -- what", "Wait—what", Some("Wait—what")),
            ("wait -- what", "Wait what", None),
            ("{sigh}", "sigh} now", Some("sigh}")),
            ("so | and", "so and", None),
            ("e.g.", "e.g. this", Some("e.g.")),
            ("don’t even", "Don't even", Some("Don't even")),
            ("cutting edge", "cutting-edge", Some("cutting-edge")),
            ("cutting edge", "cutting edge-case", None),
            ("cold", "colder", None),
        ] {
            assert_eq!(matches(phrase, prose), expected, "{phrase:?} in {prose:?}");
        }
        assert_eq!(Pattern::literal("at the end of").unwrap(), Pattern::parse("at the end of").unwrap());
        assert!(Pattern::literal("{ ?").is_err());
    }

    #[test]
    fn words_match_whole_across_lines_case_and_typography() {
        assert_eq!(hit("in the dark", "He sat in the darkness."), None);
        assert_eq!(hit("in the dark", "He sat in\n  the Dark."), Some("in\n  the Dark"));
        assert_eq!(hit("in the dark", "within the dark"), None);
        assert_eq!(hit("it's worth noting", "It\u{2019}s worth noting"), Some("It\u{2019}s worth noting"));
        assert_eq!(hit("all's well", "alls well"), None);
        assert_eq!(hit("cutting edge", "a cutting\u{2011}edge lab"), Some("cutting\u{2011}edge"));
        assert_eq!(hit("state-of-the-art", "state of the art"), Some("state of the art"));
        assert_eq!(hit("cutting edge", "a cutting edge-case"), None);
        assert_eq!(hit("at {poss} wits' end", "at her wits\u{2019} end."), Some("at her wits\u{2019} end"));
        assert_eq!(hit("hindsight is 20/20", "Hindsight is 20/20."), Some("Hindsight is 20/20"));
        assert_eq!(hit("catch-22", "a catch-22."), Some("catch-22"));
        assert_eq!(hit("catch-22", "a catch-220"), None);
        assert_eq!(hit("cold as ice", "_cold_ as *ice*"), Some("cold_ as *ice"));
    }

    #[test]
    fn slots_cover_pronouns_possessive_nouns_and_options() {
        assert_eq!(hit("eat {poss} hat", "I eat their hat"), Some("eat their hat"));
        assert_eq!(hit("eat {poss} hat", "I eat Mara's hat"), None);
        for whose in ["Mara\u{2019}s", "the girls'", "her", "the"] {
            let text = format!("chills ran down {whose} spine");
            let pattern = if whose.contains(' ') {
                "chills ran down ...1 {whose} spine"
            } else {
                "chills ran down {whose} spine"
            };
            assert_eq!(hit(pattern, &text), Some(text.as_str()), "{whose}");
        }
        assert_eq!(hit("chills ran down {whose} spine", "chills ran down girls spine"), None);
        assert_eq!(hit("blood {boiled|ran cold}", "His blood ran cold"), Some("blood ran cold"));
        assert_eq!(hit("told {obj} {so|}", "told them"), Some("told them"));
        assert_eq!(hit("told {obj} {so|}", "told them so"), Some("told them so"));
        assert_eq!(hit("shoot {refl} in", "shoot himself in"), Some("shoot himself in"));
        assert_eq!(hit("sent shivers? down", "sent shiver down"), Some("sent shiver down"));
        for text in ["makes a choice", "Made an informed choice", "making a choice"] {
            assert_eq!(hit("{make} {a} choice", text), Some(text), "{text}");
        }
        for text in ["makes the choice", "made a very bad choice", "made choice"] {
            assert_eq!(hit("{make} {a} choice", text), None, "{text}");
        }
        assert_eq!(hit("{be} indicative of", "They were indicative of"), Some("were indicative of"));
    }

    #[test]
    fn filler_and_pauses_are_bounded() {
        let pattern = "heart ...2 {verb:pound}";
        assert_eq!(hit(pattern, "heart pounded"), Some("heart pounded"));
        assert_eq!(hit(pattern, "heart began to pound"), Some("heart began to pound"));
        assert_eq!(hit(pattern, "heart at last began to pound"), None);
        assert_eq!(hit(pattern, "heart, he pounded"), None);
        assert_eq!(hit("last, but not least", "last but not least"), Some("last but not least"));
        assert_eq!(hit("last, but not least", "last \u{2014} but not least"), Some("last \u{2014} but not least"));
        assert_eq!(hit("last, but not least", "last... but not least"), Some("last... but not least"));
        assert_eq!(hit("cold as ice", "cold, as ice"), None);
        assert_eq!(hit("cold as ice", "cold\" as ice"), None);
        assert_eq!(hit("cold as ice", "cold. As ice"), None);
    }

    #[test]
    fn verbs_inflect_by_rule_or_table() {
        for (base, forms) in [
            ("send", "send sends sending sent"),
            ("grin", "grin grins grinning grinned"),
            ("cry", "cry cries crying cried"),
            ("tie", "tie ties tying tied"),
            ("toe", "toe toes toeing toed"),
            ("heat", "heat heats heating heated"),
            ("open", "open opens opening opened"),
            ("batten", "batten battens battening battened"),
            ("pass", "pass passes passing passed"),
            ("weather", "weather weathers weathering weathered"),
            ("have", "have has having had"),
            ("go", "go goes going went gone"),
            ("play", "play plays playing played"),
            ("quit", "quit quits quitting"),
            ("bite", "bite bites biting bit bitten"),
        ] {
            assert_eq!(inflections(base).join(" "), forms);
        }
        assert!(IRREGULAR.is_sorted_by_key(|entry| entry.0));
    }

    #[test]
    fn malformed_patterns_are_rejected() {
        for entry in [
            "",
            "{a|b",
            "a}",
            "...",
            "... end",
            "start ...",
            "start ,",
            "{poss}self",
            "pre{poss}",
            "{}",
            "a ...9 b",
            "{a|} b",
            "{whose} hat",
        ] {
            assert!(Pattern::parse(entry).is_err(), "{entry:?}");
        }
    }
}
