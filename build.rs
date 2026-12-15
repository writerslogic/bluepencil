use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

#[path = "src/text/syllable_rules.rs"]
mod syllable_rules;

const CMUDICT: &str = "data/cmudict.dict";
const FREQUENCY: &str = "data/english_frequency.tsv";

fn main() {
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={CMUDICT}");
    println!("cargo:rerun-if-changed={FREQUENCY}");
    println!("cargo:rerun-if-changed=src/text/syllable_rules.rs");
    let hash = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| format!(" ({})", s.trim()))
        .unwrap_or_default();
    println!("cargo:rustc-env=BLUEPENCIL_GIT_HASH={hash}");

    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let compile = |source: &str, table: &str, build: fn(&str) -> Vec<u8>| {
        let text = std::fs::read_to_string(source).unwrap_or_else(|e| panic!("reading {source}: {e}"));
        std::fs::write(out.join(table), build(&text)).unwrap_or_else(|e| panic!("writing {table}: {e}"));
    };
    compile(CMUDICT, "syllables.bin", syllable_table);
    compile(FREQUENCY, "frequency.bin", frequency_table);
}

/// Appends a row in the format `src/text/table.rs` reads.
fn push_row(table: &mut Vec<u8>, word: &str, value: &[u8]) {
    assert!(value.iter().all(|&b| b < b'!') && word.bytes().all(|b| b >= b'!') && !word.is_empty(), "{word}");
    table.extend_from_slice(word.as_bytes());
    table.extend_from_slice(value);
}

/// Every word with its Zipf score in hundredths, as two base-32 digits.
fn frequency_table(source: &str) -> Vec<u8> {
    let mut table = Vec::new();
    let mut previous = "";
    for line in source.lines().filter(|line| !line.starts_with('#')) {
        let (word, zipf) = line.split_once('\t').unwrap_or_else(|| panic!("{FREQUENCY}: no tab in {line:?}"));
        let hundredths = (zipf.parse::<f64>().unwrap_or_else(|e| panic!("{FREQUENCY}: {line:?}: {e}")) * 100.0).round();
        assert!(
            (0.0..1024.0).contains(&hundredths) && previous < word,
            "{FREQUENCY}: {line:?} is out of range or order"
        );
        previous = word;
        push_row(&mut table, word, &[(hundredths as u16 / 32) as u8, (hundredths as u16 % 32) as u8]);
    }
    table
}

/// The sorted words whose spelling misleads `estimate`, each followed by its count as a byte.
fn syllable_table(source: &str) -> Vec<u8> {
    let mut counts: BTreeMap<&str, u8> = BTreeMap::new();
    for line in source.lines() {
        let mut fields = line.split('#').next().unwrap_or_default().split_whitespace();
        // "word(2)" is an alternative pronunciation; the first is the usual one.
        let Some(word) = fields.next().filter(|word| !word.contains('(')) else { continue };
        let phones: Vec<&str> = fields.collect();
        // Only vowels carry a stress digit.
        let mut count = phones.iter().filter(|phone| phone.ends_with(['0', '1', '2'])).count();
        // Dictionaries give "fire" and "hour" one syllable; CMUdict writes the glide as a second vowel.
        let glide = |vowel: &str| phones.windows(2).any(|pair| pair[0].starts_with(vowel) && pair[1] == "ER0");
        if word.contains("ire") && glide("AY") || word.contains("our") && glide("AW") {
            count -= 1;
        }
        counts.entry(word).or_insert(count.try_into().expect("a word has few syllables"));
    }
    let mut table = Vec::new();
    for (word, count) in counts {
        if count > 0 && usize::from(count) != syllable_rules::estimate(word) {
            push_row(&mut table, word, &[count]);
        }
    }
    table
}
