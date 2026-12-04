#![no_main]

use bluepencil::{Document, Format, Span};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&selector, rest)) = data.split_first() else { return };
    let Ok(source) = std::str::from_utf8(rest) else { return };
    let format = match selector % 3 {
        0 => Format::Plain,
        1 => Format::Markdown,
        _ => Format::Fountain,
    };
    let mut doc = Document::parse("fuzz", source, format);
    // Exercised for the panics/OOB indexing they could hide, not their output:
    // every span a parser hands back must slice cleanly out of `prose`.
    for word in doc.words() {
        let _ = word.span.slice(&doc.prose);
    }
    for heading in &doc.headings {
        let _ = heading.span.slice(&doc.prose);
    }
    let boundary = |fraction: u8| {
        let offset = usize::from(fraction) * source.len() / 255;
        (0..=offset).rev().find(|&i| source.is_char_boundary(i)).unwrap()
    };
    let from = boundary(rest.first().copied().unwrap_or_default());
    let to = boundary(rest.last().copied().unwrap_or_default());
    let start = from.min(to);
    let end = from.max(to);
    let replacement = ["", "é. ", "😀 ", "\n\n", "`", "> ", "2. "][usize::from(selector / 3) % 7];
    doc.replace(Span::new(start, end), replacement).unwrap();
    let fresh = Document::parse("fuzz", doc.source.as_str(), format);
    assert_eq!(doc.prose, fresh.prose);
    assert!(doc.words().map(|w| (w.span, &w.lower)).eq(fresh.words().map(|w| (w.span, &w.lower))));
    assert_eq!(doc.utf16_position(start), fresh.utf16_position(start));
});
