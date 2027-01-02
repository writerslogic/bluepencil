/// Light stemmer so echoes catch `door`/`doors` and `city`/`cities` without over-merging.
pub fn stem(word: &str) -> String {
    stem_borrowed(word).into_owned()
}

pub(crate) fn stem_borrowed(word: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    let w = word.strip_suffix("'s").unwrap_or(word);
    if w.len() <= 3 {
        return Cow::Borrowed(w);
    }
    if let Some(base) = w.strip_suffix("ies") {
        return Cow::Owned(format!("{base}y"));
    }
    for suffix in ["sses", "ches", "shes", "xes"] {
        if w.ends_with(suffix) {
            return Cow::Borrowed(&w[..w.len() - 2]);
        }
    }
    if w.ends_with('s') && !w.ends_with("ss") && !w.ends_with("us") && !w.ends_with("is") {
        return Cow::Borrowed(&w[..w.len() - 1]);
    }
    Cow::Borrowed(w)
}
