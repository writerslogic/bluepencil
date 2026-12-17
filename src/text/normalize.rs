/// Lowercases and maps typographic apostrophes and hyphens to ASCII so `don’t` and `don't` match.
/// Bidi controls and Arabic tatweel are dropped. Accents and ZWNJ/ZWJ are kept, as they distinguish words.
pub fn fold(word: &str) -> String {
    if word.is_ascii() {
        return word.to_ascii_lowercase();
    }
    word.chars().filter(|&c| !PADS.contains(&c) && !is_invisible(c)).flat_map(fold_char).collect()
}

/// `text` without the padding that stands in for markup.
pub fn visible(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains(PADS) { text.replace(PADS, "").into() } else { text.into() }
}

/// The soft hyphen (two bytes) and word joiner (three). Both are invisible and belong to the word
/// around them, so markup inside a word can be replaced by them without moving any offset.
pub(crate) const PADS: [char; 2] = ['\u{AD}', '\u{2060}'];

/// Directional marks, embeddings, overrides and isolates, which change how text is laid out but not which word
/// is written.
pub(crate) fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// A bidi control or the Arabic elongation stroke, tatweel.
fn is_invisible(c: char) -> bool {
    is_bidi_control(c) || c == '\u{640}'
}

pub(crate) fn fold_char(c: char) -> impl Iterator<Item = char> {
    c.to_lowercase().map(|c| match c {
        '\u{2019}' | '\u{2018}' | '\u{02BC}' => '\'',
        '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2212}' => '-',
        c => c,
    })
}

#[cfg(test)]
mod tests {
    use super::fold;

    #[test]
    fn fold_drops_bidi_controls_and_tatweel_but_keeps_accents_and_joiners() {
        assert_eq!(fold("a\u{200F}b\u{202E}c\u{2067}"), "abc");
        assert_eq!(fold("ســلام"), fold("سلام"));
        assert_eq!(fold("می\u{200C}روم"), "می\u{200C}روم");
        for (a, b) in [("si", "sí"), ("el", "él"), ("ou", "où")] {
            assert_ne!(fold(a), fold(b));
        }
    }
}
