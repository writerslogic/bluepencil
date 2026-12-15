use std::collections::HashSet;

use super::Parsed;
use super::splice::{Splice, title};
use crate::document::Heading;
use crate::span::Span;

/// Longest argument that is looked for, so an unclosed brace cannot make parsing quadratic.
const MAX_ARGUMENT: usize = 16 * 1024;

/// Environments that hold no prose.
const SKIPPED: [&str; 24] = [
    "align",
    "algorithm",
    "algorithmic",
    "array",
    "comment",
    "displaymath",
    "eqnarray",
    "equation",
    "figure",
    "filecontents",
    "flalign",
    "gather",
    "longtable",
    "lstlisting",
    "math",
    "minted",
    "multline",
    "table",
    "tabular",
    "tabularx",
    "thebibliography",
    "tikzpicture",
    "titlepage",
    "verbatim",
];

const QUOTES: [&str; 4] = ["displayquote", "quotation", "quote", "verse"];

/// Commands whose arguments are settings, references, or notes.
const DROPPED: [&str; 48] = [
    "addcontentsline",
    "addtocounter",
    "addtolength",
    "author",
    "bibliography",
    "bibliographystyle",
    "caption",
    "color",
    "date",
    "definecolor",
    "documentclass",
    "endnote",
    "eqref",
    "fontsize",
    "footnote",
    "footnotemark",
    "footnotetext",
    "geometry",
    "glossary",
    "graphicspath",
    "hspace",
    "hypersetup",
    "include",
    "includegraphics",
    "index",
    "input",
    "label",
    "linespread",
    "marginpar",
    "markboth",
    "markright",
    "newcommand",
    "pageref",
    "pagenumbering",
    "pagestyle",
    "ref",
    "renewcommand",
    "setcounter",
    "setlength",
    "setstretch",
    "sidenote",
    "thanks",
    "thispagestyle",
    "title",
    "todo",
    "url",
    "usepackage",
    "vspace",
];

/// Commands whose first argument is a setting and whose second is prose.
const FIRST_DROPPED: [&str; 5] = ["foreignlanguage", "href", "raisebox", "scalebox", "textcolor"];

const PARAGRAPHS: [&str; 9] =
    ["bigskip", "cleardoublepage", "clearpage", "item", "medskip", "newpage", "pagebreak", "par", "smallskip"];

const SYMBOLS: [(&str, &str); 24] = [
    ("AE", "Æ"),
    ("LaTeX", "LaTeX"),
    ("OE", "Œ"),
    ("TeX", "TeX"),
    ("aa", "å"),
    ("ae", "æ"),
    ("copyright", "©"),
    ("dots", "…"),
    ("l", "ł"),
    ("ldots", "…"),
    ("o", "ø"),
    ("oe", "œ"),
    ("pounds", "£"),
    ("ss", "ß"),
    ("textbackslash", "\\"),
    ("textellipsis", "…"),
    ("textemdash", "—"),
    ("textendash", "–"),
    ("textquotedblleft", "“"),
    ("textquotedblright", "”"),
    ("textquoteleft", "‘"),
    ("textquoteright", "’"),
    ("textregistered", "®"),
    ("texttrademark", "™"),
];

pub fn parse(source: &str) -> Parsed {
    let start = source.find("\\begin{document}").unwrap_or(0);
    let end = source.find("\\end{document}").filter(|&end| end >= start).unwrap_or(source.len());
    let mut reader = Reader { source: &source[..end], out: Splice::default(), ..Reader::default() };
    reader.out.block(start);
    reader.read();
    reader.out.block(source.len() - end);
    reader.out.finish()
}

#[derive(Default)]
struct Reader<'a> {
    source: &'a str,
    out: Splice,
    quotes: Vec<usize>,
    /// What each open brace writes when it closes.
    braces: Vec<&'static str>,
    unclosed: HashSet<&'a str>,
}

impl<'a> Reader<'a> {
    fn read(&mut self) {
        while self.out.at() < self.source.len() {
            let at = self.out.at();
            let rest = &self.source[at..];
            let len = rest.find(['\\', '%', '$', '{', '}', '~', '&', '`', '\'']).unwrap_or(rest.len());
            if len > 0 {
                self.out.text(&rest[..len]);
                continue;
            }
            match rest.as_bytes()[0] {
                b'\\' => self.command(rest),
                b'%' => {
                    let line = rest.find('\n').unwrap_or(rest.len());
                    let alone = self.source[..at].rsplit('\n').next().is_some_and(|before| before.trim().is_empty());
                    // A line that is only a comment does not end the paragraph around it.
                    self.out.space(if alone { (line + 1).min(rest.len()) } else { line });
                }
                b'$' => self.math(rest),
                b'{' => {
                    self.braces.push("");
                    self.out.drop(1);
                }
                b'}' => match self.braces.pop() {
                    Some("") | None => self.out.drop(1),
                    Some(close) => self.out.text(close),
                },
                b'`' if rest.starts_with("``") => {
                    self.out.space(1);
                    self.out.text("\"");
                }
                b'\'' if rest.starts_with("''") => self.out.replace(2, "\""),
                b'`' | b'\'' => self.out.text("'"),
                _ => self.out.space(1),
            }
        }
    }

    fn math(&mut self, rest: &str) {
        let fence = if rest.starts_with("$$") { "$$" } else { "$" };
        let body = &rest[fence.len()..];
        let paragraph = &body[..floor(body, MAX_ARGUMENT)];
        let paragraph = &paragraph[..paragraph.find("\n\n").unwrap_or(paragraph.len())];
        match paragraph.find(fence) {
            Some(end) => self.out.space(end + 2 * fence.len()),
            None => self.out.space(fence.len()),
        }
    }

    fn command(&mut self, rest: &'a str) {
        let name_len = rest[1..].bytes().take_while(u8::is_ascii_alphabetic).count();
        if name_len == 0 {
            return self.control_symbol(rest);
        }
        let name = &rest[1..1 + name_len];
        let mut len = 1 + name_len + usize::from(rest[1 + name_len..].starts_with('*'));
        let level = match name {
            "part" | "chapter" => 1,
            "section" => 2,
            "subsection" => 3,
            "subsubsection" => 4,
            "paragraph" => 5,
            "subparagraph" => 6,
            _ => 0,
        };
        if level > 0 {
            len += options(&rest[len..]);
            let Some(argument) = group(&rest[len..]) else { return self.out.block(len) };
            let text = title(&parse(&rest[len + 1..len + argument - 1]).prose);
            let at = self.out.at();
            self.out.headings.push(Heading { level, title: text, span: Span::new(at, at + len + argument) });
            return self.out.block(len + argument);
        }
        if let "begin" | "end" = name {
            return self.environment(rest, len, name == "begin");
        }
        if let Some((_, symbol)) = SYMBOLS.iter().find(|(known, _)| *known == name) {
            let braces = if rest[len..].starts_with("{}") { 2 } else { 0 };
            return if symbol.len() <= len + braces {
                self.out.replace(len + braces, symbol)
            } else {
                self.out.drop(len + braces)
            };
        }
        if let Some(mark) = accent(name)
            && let Some((letter, argument)) = accented(&rest[len..])
        {
            return self.accent(len + argument, letter, mark);
        }
        if name == "enquote" && rest[len..].starts_with('{') {
            self.out.space(len);
            self.out.text("\"");
            return self.braces.push("\"");
        }
        if PARAGRAPHS.contains(&name) {
            return self.out.block(len + options(&rest[len..]));
        }
        if DROPPED.contains(&name) || name.contains("cite") {
            loop {
                let next = options(&rest[len..]);
                let next = if next > 0 { next } else { group(&rest[len..]).unwrap_or(0) };
                if next == 0 {
                    return self.out.drop(len);
                }
                len += next;
            }
        }
        len += options(&rest[len..]);
        if FIRST_DROPPED.contains(&name) {
            len += group(&rest[len..]).unwrap_or(0);
        }
        // "\em word" ends at the space; "\emph{word}" may continue a word.
        self.out.drop(len);
    }

    fn control_symbol(&mut self, rest: &str) {
        let Some(symbol) = rest[1..].chars().next() else { return self.out.drop(1) };
        let mark = match symbol {
            '\'' => '\u{301}',
            '`' => '\u{300}',
            '^' => '\u{302}',
            '"' => '\u{308}',
            '~' => '\u{303}',
            '=' => '\u{304}',
            '.' => '\u{307}',
            '%' | '&' | '#' | '$' | '_' | '{' | '}' => {
                self.out.space(1);
                return self.out.text(&rest[1..2]);
            }
            '-' => return self.out.drop(2),
            '(' | '[' => {
                let close = if symbol == '(' { "\\)" } else { "\\]" };
                let body = &rest[..floor(rest, MAX_ARGUMENT)];
                return self.out.space(body.find(close).map_or(2, |end| end + 2));
            }
            '\\' => {
                let star = usize::from(rest[2..].starts_with('*'));
                return self.out.space(2 + star + options(&rest[2 + star..]));
            }
            _ => return self.out.space(1 + symbol.len_utf8()),
        };
        match accented(&rest[2..]) {
            Some((letter, argument)) => self.accent(2 + argument, letter, mark),
            None => self.out.drop(2),
        }
    }

    /// A one-byte letter and its two-byte mark never need more than the command that wrote them.
    fn accent(&mut self, bytes: usize, letter: char, mark: char) {
        self.out.replace(bytes, &format!("{letter}{mark}"));
    }

    fn environment(&mut self, rest: &'a str, len: usize, begins: bool) {
        let Some(argument) = group(&rest[len..]) else { return self.out.block(len) };
        let name = &rest[len + 1..len + argument - 1];
        let mut len = len + argument;
        let at = self.out.at();
        if SKIPPED.contains(&name.trim_end_matches('*')) && begins && !self.unclosed.contains(name) {
            let close = format!("\\end{{{name}}}");
            match rest.find(&close) {
                Some(end) => return self.out.block(end + close.len()),
                None => {
                    self.unclosed.insert(name);
                }
            }
        }
        if begins {
            loop {
                let next = options(&rest[len..]);
                let next = if next > 0 { next } else { group(&rest[len..]).unwrap_or(0) };
                if next == 0 {
                    break;
                }
                len += next;
            }
        }
        if QUOTES.contains(&name) {
            if begins {
                self.quotes.push(at);
            } else if let Some(start) = self.quotes.pop()
                && self.quotes.is_empty()
            {
                self.out.block_quotes.push(Span::new(start, at + len));
            }
        }
        self.out.block(len);
    }
}

/// The combining mark of an accent that is written as a letter, such as `\c{c}`.
fn accent(name: &str) -> Option<char> {
    Some(match name {
        "c" => '\u{327}',
        "v" => '\u{30C}',
        "u" => '\u{306}',
        "H" => '\u{30B}',
        "k" => '\u{328}',
        "r" => '\u{30A}',
        _ => return None,
    })
}

/// The ASCII letter an accent applies to, braced or bare, and the bytes it takes.
fn accented(rest: &str) -> Option<(char, usize)> {
    let space = rest.len() - rest.trim_start_matches(' ').len();
    match &rest.as_bytes()[space..] {
        [b'{', b'\\', letter @ (b'i' | b'j'), b'}', ..] => Some((*letter as char, space + 4)),
        [b'{', letter, b'}', ..] if letter.is_ascii_alphabetic() => Some((*letter as char, space + 3)),
        [b'\\', letter @ (b'i' | b'j'), ..] => Some((*letter as char, space + 2)),
        [letter, ..] if letter.is_ascii_alphabetic() => Some((*letter as char, space + 1)),
        _ => None,
    }
}

/// Bytes of the `[options]` at the start of `rest`, if any.
fn options(rest: &str) -> usize {
    if !rest.starts_with('[') {
        return 0;
    }
    let body = &rest[..floor(rest, MAX_ARGUMENT)];
    let line = &body[..body.find("\n\n").unwrap_or(body.len())];
    line.find(']').map_or(0, |end| end + 1)
}

/// Bytes of the `{argument}` at the start of `rest`, braces included.
fn group(rest: &str) -> Option<usize> {
    if !rest.starts_with('{') {
        return None;
    }
    let mut depth = 0usize;
    let mut escaped = false;
    for (at, byte) in rest.bytes().enumerate().take(MAX_ARGUMENT) {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn floor(text: &str, at: usize) -> usize {
    (0..=at.min(text.len())).rev().find(|&at| text.is_char_boundary(at)).unwrap_or(0)
}
