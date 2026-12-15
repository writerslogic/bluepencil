/// The entries of a user word list: one per line, `#` comments allowed.
pub fn parse_list(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(crate::text::normalize::fold)
        .collect()
}
