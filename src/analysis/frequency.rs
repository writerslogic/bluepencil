use crate::document::Document;
use crate::lexicon::Lexicons;

/// Words of at least `min_length` characters across the documents, most frequent first.
pub fn frequency(
    docs: &[Document],
    lex: &Lexicons,
    include_stopwords: bool,
    min_length: usize,
) -> Vec<(String, usize)> {
    super::ranked(
        docs.iter().flat_map(Document::frequencies).filter(|(word, _)| {
            (include_stopwords || !lex.stopwords.contains(word)) && word.chars().count() >= min_length
        }),
    )
}

/// The first `limit` of [`frequency`].
pub fn top(
    docs: &[Document],
    lex: &Lexicons,
    include_stopwords: bool,
    min_length: usize,
    limit: usize,
) -> Vec<(String, usize)> {
    let mut words = frequency(docs, lex, include_stopwords, min_length);
    words.truncate(limit);
    words
}
