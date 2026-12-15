pub mod abbreviations;
pub mod lemma;
pub mod normalize;
pub mod paragraph;
pub(crate) mod quotes;
pub mod sentence;
mod syllable_rules;
pub mod syllables;
pub(crate) mod table;
pub mod tokenize;

/// The first character from `at` on that `wanted` accepts, and where it is. Most bytes are passed
/// over by `lead`, which must accept the first byte of every such character.
pub(crate) fn find(
    text: &str,
    mut at: usize,
    lead: impl Fn(u8) -> bool,
    wanted: impl Fn(char) -> bool,
) -> Option<(usize, char)> {
    loop {
        at += text.as_bytes()[at..].iter().position(|&byte| lead(byte))?;
        let c = text[at..].chars().next()?;
        if wanted(c) {
            return Some((at, c));
        }
        at += c.len_utf8();
    }
}

/// How many bytes `wanted` accepts.
pub(crate) fn count(text: &str, wanted: impl Fn(u8) -> bool) -> usize {
    // A block of at most 255 bytes can be summed in bytes, which compilers vectorize well.
    let blocks = text.as_bytes().chunks(255);
    blocks.map(|block| usize::from(block.iter().map(|&byte| u8::from(wanted(byte))).sum::<u8>())).sum()
}

/// How many characters start in the text.
pub(crate) fn characters(text: &str) -> usize {
    count(text, |byte| byte & 0xC0 != 0x80)
}
