pub const STOPWORDS: &str = include_str!("../../data/stopwords.txt");
pub const SNOWBALL_STOPWORDS: &str = include_str!("../../data/snowball-stopwords.txt");
pub const FILTER_WORDS: &str = include_str!("../../data/filter_words.txt");
pub const HEDGES: &str = include_str!("../../data/hedges.txt");
pub const CLICHE_IDIOMS: &str = include_str!("../../data/cliche-idioms.txt");
pub const CLICHE_FICTION: &str = include_str!("../../data/cliche-fiction.txt");
pub const CLICHE_ESSAY_CORPORATE: &str = include_str!("../../data/cliche-essay-corporate.txt");
pub const REDUNDANCIES: &str = include_str!("../../data/redundancies.txt");
pub const AI_SLOP: &str = include_str!("../../data/ai-slop.txt");
pub const DIALOGUE_TAGS: &str = include_str!("../../data/dialogue-tags.txt");
pub const DIALOGUE_TAGS_INVALID_BEATS: &str = include_str!("../../data/dialogue-tags-invalid-beats.txt");
pub const THOUGHT_TAGS: &str = include_str!("../../data/thought-tags.txt");
pub const SAID_BOOKISMS: &str = include_str!("../../data/said-bookisms.txt");
pub const NOMINALIZATIONS: &str = include_str!("../../data/nominalizations.tsv");
pub const ABBREVIATIONS: &str = include_str!("../../data/abbreviations.txt");
pub const IRREGULAR_PARTICIPLES: &str = include_str!("../../data/irregular_participles.txt");
pub const ADJECTIVAL_PARTICIPLES: &str = include_str!("../../data/adjectival-participles.txt");
pub const SYLLABLE_EXCEPTIONS: &str = include_str!("../../data/syllable_exceptions.tsv");
pub const NOT_ADVERBS: &str = include_str!("../../data/not_adverbs.txt");

/// Non-empty, non-comment lines of an embedded list.
pub fn lines(src: &'static str) -> impl Iterator<Item = &'static str> {
    src.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'))
}
