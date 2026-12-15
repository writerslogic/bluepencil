use anyhow::{Result, bail};

const MAX_GROUP_DEPTH: usize = 1024;

/// Groups that hold settings, notes, or page furniture instead of running text.
const SKIPPED: [&str; 24] = [
    "annotation",
    "atnauthor",
    "atnid",
    "bkmkend",
    "bkmkstart",
    "colortbl",
    "filetbl",
    "fldinst",
    "fonttbl",
    "footer",
    "footerf",
    "footerl",
    "footerr",
    "footnote",
    "header",
    "headerf",
    "headerl",
    "headerr",
    "info",
    "listtext",
    "object",
    "pict",
    "pntext",
    "stylesheet",
];

/// Characters 0x80 to 0x9F of Windows-1252; the rest of the code page is Latin-1.
const WINDOWS_1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}', '\u{90}', '‘', '’',
    '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
];

#[derive(Debug, PartialEq)]
pub struct Paragraph {
    /// 1 to 6 for a heading, 0 for body text.
    pub level: usize,
    pub text: String,
}

#[derive(Clone, Copy)]
struct Group {
    skipped: bool,
    /// Characters that follow `\u` for readers without Unicode.
    fallback: usize,
}

/// The visible paragraphs of an RTF file.
pub fn paragraphs(bytes: &[u8]) -> Result<Vec<Paragraph>> {
    if !bytes.starts_with(b"{\\rtf") {
        bail!("not an RTF file");
    }
    let mut reader = Reader { bytes, at: 0, out: Vec::new(), text: String::new(), level: 0, high: None, pending: 0 };
    reader.read()?;
    reader.end_paragraph();
    Ok(reader.out)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    out: Vec<Paragraph>,
    text: String,
    level: usize,
    high: Option<u16>,
    /// Fallback characters still to be ignored.
    pending: usize,
}

impl Reader<'_> {
    fn read(&mut self) -> Result<()> {
        let mut group = Group { skipped: false, fallback: 1 };
        let mut outer = Vec::new();
        while let Some(&byte) = self.bytes.get(self.at) {
            self.at += 1;
            match byte {
                b'{' => {
                    if outer.len() == MAX_GROUP_DEPTH {
                        bail!("RTF groups nest deeper than {MAX_GROUP_DEPTH} levels");
                    }
                    outer.push(group);
                    self.pending = 0;
                }
                b'}' => {
                    let Some(parent) = outer.pop() else { break };
                    group = parent;
                    self.pending = 0;
                    if outer.is_empty() {
                        break;
                    }
                }
                b'\\' => self.control(&mut group),
                b'\r' | b'\n' => {}
                byte => self.push(group, if byte < 0x80 { byte as char } else { windows_1252(byte) }),
            }
        }
        Ok(())
    }

    fn control(&mut self, group: &mut Group) {
        let Some(&first) = self.bytes.get(self.at) else { return };
        if !first.is_ascii_alphabetic() {
            self.at += 1;
            match first {
                b'\'' => {
                    let code = self.bytes.get(self.at..self.at + 2).and_then(|hex| std::str::from_utf8(hex).ok());
                    if let Some(byte) = code.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                        self.at += 2;
                        self.push(*group, windows_1252(byte));
                    }
                }
                b'*' => group.skipped = true,
                b'\r' | b'\n' => self.paragraph(*group),
                b'~' => self.push(*group, ' '),
                b'_' => self.push(*group, '-'),
                b'\\' | b'{' | b'}' => self.push(*group, first as char),
                _ => {}
            }
            return;
        }
        let start = self.at;
        while self.bytes.get(self.at).is_some_and(u8::is_ascii_alphabetic) {
            self.at += 1;
        }
        let word = std::str::from_utf8(&self.bytes[start..self.at]).unwrap_or_default();
        let digits = self.at;
        self.at += usize::from(self.bytes.get(self.at) == Some(&b'-'));
        while self.bytes.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }
        let number = std::str::from_utf8(&self.bytes[digits..self.at]).ok().and_then(|n| n.parse::<i64>().ok());
        self.at += usize::from(self.bytes.get(self.at) == Some(&b' '));
        match word {
            "par" | "sect" | "page" | "row" => self.paragraph(*group),
            "pard" if !group.skipped => self.level = 0,
            "outlinelevel" if !group.skipped => {
                self.level = number.and_then(|n| usize::try_from(n).ok()).filter(|n| *n < 6).map_or(0, |n| n + 1);
            }
            "line" | "tab" | "cell" | "emspace" | "enspace" => self.push(*group, ' '),
            "emdash" => self.push(*group, '—'),
            "endash" => self.push(*group, '–'),
            "lquote" => self.push(*group, '‘'),
            "rquote" => self.push(*group, '’'),
            "ldblquote" => self.push(*group, '“'),
            "rdblquote" => self.push(*group, '”'),
            "bullet" => self.push(*group, '•'),
            "uc" => group.fallback = number.and_then(|n| usize::try_from(n).ok()).unwrap_or(1),
            "u" => {
                // RTF writes UTF-16 units as signed numbers.
                self.pending = 0;
                let unit = number.and_then(|n| u16::try_from(n & 0xFFFF).ok()).unwrap_or(0xFFFD);
                self.unit(*group, unit);
                self.pending = group.fallback;
            }
            "bin" => {
                let length = number.and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
                self.at = self.at.saturating_add(length).min(self.bytes.len());
            }
            word if SKIPPED.contains(&word) => group.skipped = true,
            _ => {}
        }
    }

    fn unit(&mut self, group: Group, unit: u16) {
        let high = self.high.take();
        if (0xD800..0xDC00).contains(&unit) {
            self.high = Some(unit);
            return;
        }
        let units = high.into_iter().chain([unit]);
        for c in char::decode_utf16(units).flatten() {
            self.push(group, c);
        }
    }

    fn push(&mut self, group: Group, c: char) {
        if self.pending > 0 {
            self.pending -= 1;
        } else if !group.skipped {
            self.text.push(c);
        }
    }

    fn paragraph(&mut self, group: Group) {
        if !group.skipped {
            self.end_paragraph();
        }
    }

    fn end_paragraph(&mut self) {
        let text = std::mem::take(&mut self.text);
        if !text.trim().is_empty() {
            self.out.push(Paragraph { level: self.level, text: text.trim().to_string() });
        }
    }
}

fn windows_1252(byte: u8) -> char {
    match byte {
        0x80..=0x9F => WINDOWS_1252[usize::from(byte - 0x80)],
        byte => byte as char,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(rtf: &str) -> Vec<(usize, String)> {
        paragraphs(rtf.as_bytes()).unwrap().into_iter().map(|p| (p.level, p.text)).collect()
    }

    #[test]
    fn reads_quotes_unicode_headings_and_skips_settings() {
        let rtf = r"{\rtf1\ansi\ansicpg1252{\fonttbl{\f0 Times;}}{\*\generator Word;}{\stylesheet{\s1 heading 1;}}
\pard\outlinelevel0 One\par
\pard \'93It didn\'92t,\'94 said Zo\u233 ?.{\footnote A note.} \ldblquote Go\rdblquote\emdash now.\par
\uc2\u-10179 ??\u-8704 ?? {\listtext\'95\tab}item \{a\} back\\slash\
next{\field{\*\fldinst HYPERLINK}{\fldrslt  link}}}";
        assert_eq!(
            read(rtf),
            [
                (1, "One".into()),
                (0, "“It didn’t,” said Zoé. “Go”—now.".into()),
                (0, "😀 item {a} back\\slash".into()),
                (0, "next link".into()),
            ]
        );
    }

    #[test]
    fn rejects_other_files_and_survives_truncation() {
        assert!(paragraphs(b"plain text").is_err());
        let rtf = r"{\rtf1 One\par 舗 ?\bin9 x{\b Two \'9";
        for end in 5..=rtf.len() {
            paragraphs(&rtf.as_bytes()[..end]).unwrap();
        }
        assert!(paragraphs(format!("{{\\rtf1{}", "{".repeat(5000)).as_bytes()).is_err());
    }
}
