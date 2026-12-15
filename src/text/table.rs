//! Lookup in the sorted word tables the build script writes: each word, then `width` value
//! bytes below `b'!'`, so a word's bytes and its value never mix.

pub(crate) fn find<'a>(table: &'a [u8], width: usize, word: &str) -> Option<&'a [u8]> {
    let (mut low, mut high) = (0, table.len());
    while low < high {
        let middle = low + (high - low) / 2;
        let letter = low + table[low..=middle].iter().rposition(|&b| b >= b'!')?;
        let start = table[low..letter].iter().rposition(|&b| b < b'!').map_or(low, |at| low + at + 1);
        let end = letter + table[letter..high].iter().position(|&b| b < b'!')?;
        match table[start..end].cmp(word.as_bytes()) {
            std::cmp::Ordering::Equal => return Some(&table[end..end + width]),
            std::cmp::Ordering::Less => low = end + width,
            std::cmp::Ordering::Greater => high = start,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_is_found_and_nothing_else() {
        for width in [1, 2] {
            for size in 0..40_u8 {
                let words: Vec<String> = (0..size)
                    .map(|n| {
                        format!("{}{}", "ab".repeat(n as usize % 4), (b'a' + n % 26) as char)
                            + &"z".repeat(n as usize / 26)
                    })
                    .collect();
                let mut sorted: Vec<&String> = words.iter().collect();
                sorted.sort();
                sorted.dedup();
                let table: Vec<u8> = sorted
                    .iter()
                    .enumerate()
                    .flat_map(|(at, word)| word.bytes().chain(std::iter::repeat_n(at as u8 % 32, width)))
                    .collect();
                for (at, word) in sorted.iter().enumerate() {
                    assert_eq!(find(&table, width, word), Some(&vec![at as u8 % 32; width][..]), "{word} of {size}");
                }
                for absent in ["", "A", "aba0", "zzzz"] {
                    assert_eq!(find(&table, width, absent), None);
                }
            }
        }
    }
}
