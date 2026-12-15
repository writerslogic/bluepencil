/// Lowercases and maps typographic apostrophes and hyphens to ASCII so `don’t` and `don't` match.
pub fn fold(word: &str) -> String {
    if word.is_ascii() {
        return word.to_ascii_lowercase();
    }
    word.chars().filter(|c| !PADS.contains(c)).flat_map(fold_char).collect()
}

/// `text` without the padding that stands in for markup.
pub fn visible(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains(PADS) { text.replace(PADS, "").into() } else { text.into() }
}

/// The soft hyphen (two bytes) and word joiner (three). Both are invisible and belong to the word
/// around them, so markup inside a word can be replaced by them without moving any offset.
pub(crate) const PADS: [char; 2] = ['\u{AD}', '\u{2060}'];

pub(crate) fn fold_char(c: char) -> impl Iterator<Item = char> {
    c.to_lowercase().map(|c| match c {
        '\u{2019}' | '\u{2018}' | '\u{02BC}' => '\'',
        '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2212}' => '-',
        c => c,
    })
}
