use super::Parsed;
use super::splice::{Splice, title};
use crate::document::Heading;
use crate::span::Span;

const BLOCKS: [&str; 30] = [
    "address",
    "article",
    "aside",
    "blockquote",
    "body",
    "center",
    "dd",
    "details",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "header",
    "hr",
    "html",
    "li",
    "main",
    "ol",
    "p",
    "section",
    "summary",
    "td",
    "th",
    "tr",
    "ul",
    "caption",
];

/// Elements whose content is not the author's prose. `sup` holds note numbers.
const SKIPPED: [&str; 21] = [
    "audio", "button", "canvas", "code", "head", "iframe", "kbd", "math", "nav", "noscript", "object", "pre", "samp",
    "script", "select", "style", "sup", "svg", "table", "template", "textarea",
];

const VOID: [&str; 8] = ["area", "br", "col", "hr", "img", "input", "link", "meta"];

/// `epub:type` and `role` values that mark apparatus rather than text.
const APPARATUS: [&str; 7] = ["footnote", "endnote", "rearnote", "noteref", "pagebreak", "toc", "page-list"];

struct Tag<'a> {
    name: String,
    closing: bool,
    empty: bool,
    attributes: &'a str,
    len: usize,
}

pub fn parse(source: &str) -> Parsed {
    let mut out = Splice::default();
    let mut skipping: Option<(String, usize)> = None;
    let mut heading: Option<(u8, usize, String)> = None;
    let mut quotes: Vec<usize> = Vec::new();

    while out.at() < source.len() {
        let at = out.at();
        let rest = &source[at..];
        let hidden = skipping.is_some();
        if !rest.starts_with(['<', '&']) {
            let len = rest.find(['<', '&']).unwrap_or(rest.len());
            keep(&mut out, &rest[..len], len, hidden, &mut heading);
            continue;
        }
        if rest.starts_with('&') {
            let (len, text) = entity(rest).unwrap_or((1, "&".into()));
            keep(&mut out, &text, len, hidden, &mut heading);
            continue;
        }
        if rest.starts_with("<!--") {
            out.drop(rest.find("-->").map_or(rest.len(), |end| end + 3));
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            out.space(rest.find('>').map_or(rest.len(), |end| end + 1));
            continue;
        }
        let Some(tag) = tag(rest) else {
            keep(&mut out, "<", 1, hidden, &mut heading);
            continue;
        };
        let block = BLOCKS.contains(&tag.name.as_str());
        if matches!(tag.name.as_str(), "script" | "style") && !tag.closing && !tag.empty {
            out.space(tag.len + end_of(&rest[tag.len..], &tag.name));
            continue;
        }
        if let Some((name, depth)) = &mut skipping {
            if *name == tag.name && !tag.empty {
                *depth = if tag.closing { *depth - 1 } else { *depth + 1 };
            }
            if *depth == 0 {
                skipping = None;
            }
            out.space(tag.len);
            continue;
        }
        if !tag.closing && !tag.empty && (SKIPPED.contains(&tag.name.as_str()) || apparatus(tag.attributes)) {
            skipping = Some((tag.name.clone(), 1));
            if block || matches!(tag.name.as_str(), "table" | "pre" | "nav" | "head") {
                out.block(tag.len);
            } else {
                out.drop(tag.len);
            }
            continue;
        }
        if let Some(level) = heading_level(&tag.name) {
            if !tag.closing {
                heading = Some((level, at, String::new()));
            } else if let Some((level, start, text)) = heading.take() {
                out.headings.push(Heading { level, title: title(&text), span: Span::new(start, at + tag.len) });
            }
            out.block(tag.len);
            continue;
        }
        if tag.name == "blockquote" && !tag.empty {
            if !tag.closing {
                quotes.push(at);
            } else if let Some(start) = quotes.pop()
                && quotes.is_empty()
            {
                out.block_quotes.push(Span::new(start, at + tag.len));
            }
        }
        if block {
            out.block(tag.len);
        } else if tag.name == "br" {
            out.space(tag.len);
        } else {
            out.drop(tag.len);
        }
    }
    out.finish()
}

fn keep(out: &mut Splice, text: &str, bytes: usize, hidden: bool, heading: &mut Option<(u8, usize, String)>) {
    if hidden {
        out.drop(bytes);
    } else if let Some((_, _, title)) = heading {
        title.push_str(text);
        out.space(bytes);
    } else {
        out.replace(bytes, text);
    }
}

fn heading_level(name: &str) -> Option<u8> {
    match name.as_bytes() {
        [b'h', level @ b'1'..=b'6'] => Some(level - b'0'),
        _ => None,
    }
}

fn tag(rest: &str) -> Option<Tag<'_>> {
    let closing = rest.starts_with("</");
    let from = 1 + usize::from(closing);
    let name_len = rest[from..].bytes().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b':')).count();
    if !rest[from..].starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let attributes = from + name_len;
    let mut quote = None;
    let close = rest[attributes..].bytes().position(|b| {
        match quote {
            Some(open) if open == b => quote = None,
            None if matches!(b, b'"' | b'\'') => quote = Some(b),
            _ => {}
        }
        quote.is_none() && b == b'>'
    });
    let len = close.map_or(rest.len(), |at| attributes + at + 1);
    let name = rest[from..attributes].to_ascii_lowercase();
    let body = rest[attributes..len].trim_end_matches('>');
    Some(Tag { closing, empty: body.ends_with('/') || VOID.contains(&name.as_str()), name, attributes: body, len })
}

/// Where the raw text of a `script` or `style` element ends.
fn end_of(text: &str, name: &str) -> usize {
    let bytes = text.as_bytes();
    (0..bytes.len())
        .find(|&at| {
            bytes[at..].starts_with(b"</")
                && bytes.get(at + 2..at + 2 + name.len()).is_some_and(|b| b.eq_ignore_ascii_case(name.as_bytes()))
        })
        .unwrap_or(text.len())
}

fn apparatus(attributes: &str) -> bool {
    ["epub:type=", "role="].iter().filter_map(|key| attributes.split_once(key)).any(|(_, value)| {
        let value = value.trim_start_matches(['"', '\'']);
        let value = &value[..value.find(['"', '\'']).unwrap_or(value.len())];
        value.split_whitespace().map(|word| word.trim_start_matches("doc-")).any(|word| {
            APPARATUS.iter().any(|kind| word == *kind || word.strip_suffix('s').is_some_and(|one| one == *kind))
        })
    })
}

/// A character reference at the start of `text`, as its length and what it stands for. One that is
/// unknown, or shorter than its own character, is left as written.
fn entity(text: &str) -> Option<(usize, String)> {
    let end = text.bytes().take(34).position(|b| b == b';')?;
    let name = &text[1..end];
    let value = if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => number.parse(),
        };
        char::from_u32(code.ok()?)?.to_string()
    } else {
        NAMED.iter().find(|(known, _)| *known == name)?.1.to_string()
    };
    (value.len() <= end + 1).then_some((end + 1, value.replace(['\u{A0}', '\u{2009}', '\u{202F}'], " ")))
}

/// The references English prose uses; XHTML books write the rest as characters.
const NAMED: [(&str, char); 58] = [
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", ' '),
    ("ensp", ' '),
    ("emsp", ' '),
    ("thinsp", ' '),
    ("shy", '\u{AD}'),
    ("mdash", '—'),
    ("ndash", '–'),
    ("hellip", '…'),
    ("lsquo", '‘'),
    ("rsquo", '’'),
    ("ldquo", '“'),
    ("rdquo", '”'),
    ("sbquo", '‚'),
    ("bdquo", '„'),
    ("laquo", '«'),
    ("raquo", '»'),
    ("bull", '•'),
    ("middot", '·'),
    ("copy", '©'),
    ("reg", '®'),
    ("trade", '™'),
    ("deg", '°'),
    ("sect", '§'),
    ("para", '¶'),
    ("pound", '£'),
    ("euro", '€'),
    ("cent", '¢'),
    ("yen", '¥'),
    ("frac12", '½'),
    ("frac14", '¼'),
    ("frac34", '¾'),
    ("times", '×'),
    ("agrave", 'à'),
    ("aacute", 'á'),
    ("acirc", 'â'),
    ("auml", 'ä'),
    ("aring", 'å'),
    ("aelig", 'æ'),
    ("ccedil", 'ç'),
    ("egrave", 'è'),
    ("eacute", 'é'),
    ("ecirc", 'ê'),
    ("euml", 'ë'),
    ("iacute", 'í'),
    ("icirc", 'î'),
    ("iuml", 'ï'),
    ("ntilde", 'ñ'),
    ("oacute", 'ó'),
    ("ocirc", 'ô'),
    ("ouml", 'ö'),
    ("oelig", 'œ'),
    ("uuml", 'ü'),
    ("Eacute", 'É'),
];
