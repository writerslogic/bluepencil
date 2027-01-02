use std::sync::OnceLock;

use crate::lexicon::embedded;
use foldhash::HashSet;

fn set() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| embedded::lines(embedded::ABBREVIATIONS).collect())
}

/// True when the token (without its trailing period) is a known abbreviation or an initial.
pub fn is_abbreviation(token: &str) -> bool {
    let token = token.trim_start_matches(|c: char| !c.is_alphanumeric());
    if token.is_empty() {
        return false;
    }
    let mut chars = token.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return c.is_uppercase();
    }
    if token.contains('.') {
        return true;
    }
    set().contains(token.to_lowercase().as_str())
}

pub(super) fn editor(before: &str) -> bool {
    let token = before.rsplit(|c: char| !(c.is_alphabetic() || c == '.')).next().unwrap_or_default();
    if matches!(
        token.to_lowercase().as_str(),
        "sra" | "srta" | "dra" | "ud" | "uds" | "p.ej" | "pág" | "núm" | "avda" | "cía" | "ee.uu"
    ) {
        return true;
    }
    if token.contains('.') && !token.split('.').all(|part| part.chars().count() == 1) {
        return false;
    }
    is_abbreviation(token)
}

pub(super) fn lens(before: &str, after: &str) -> bool {
    const ABBREVIATIONS: &[&str] = &[
        "Mr", "Mrs", "Ms", "Dr", "Prof", "Sr", "Jr", "St", "Ave", "Blvd", "vs", "etc", "approx", "dept", "est", "vol",
        "Gen", "Gov", "Sgt", "Cpl", "Pvt", "Lt", "Col", "Capt", "Maj", "Rev", "Hon", "Inc", "Ltd", "Corp", "e.g",
        "i.e",
    ];
    let mut start = before.len().saturating_sub(7);
    while !before.is_char_boundary(start) {
        start -= 1;
    }
    let token = before[start..]
        .rsplit(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '(' | '['))
        .next()
        .unwrap_or_default();
    let capital = after.trim_start().starts_with(char::is_uppercase);
    if token.len() == 1 && token.as_bytes()[0].is_ascii_uppercase() && token != "I" {
        return capital;
    }
    if ["a.m", "p.m", "U.S", "U.K", "U.S.A"].iter().any(|item| token.eq_ignore_ascii_case(item)) {
        return !capital;
    }
    ABBREVIATIONS.iter().any(|item| token.eq_ignore_ascii_case(item))
}
