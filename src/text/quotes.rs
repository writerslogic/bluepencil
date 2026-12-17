#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct QuoteState(u8);

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct QuoteEffect {
    open: u8,
    close: u8,
}

impl QuoteEffect {
    pub(crate) fn apply(self, state: QuoteState) -> QuoteState {
        QuoteState((state.0 & !self.close) | self.open)
    }

    pub(crate) fn then(self, next: Self) -> Self {
        Self { open: (self.open & !next.close) | next.open, close: (self.close & !next.open) | next.close }
    }

    fn record(&mut self, bit: u8, opening: bool) {
        if opening {
            self.open |= bit;
            self.close &= !bit;
        } else {
            self.close |= bit;
            self.open &= !bit;
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct QuoteEvent {
    after: usize,
    effect: QuoteEffect,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Quotes(Vec<QuoteEvent>);

impl Quotes {
    pub(crate) fn scan(text: &str) -> Self {
        let mut events = Vec::new();
        let mut effect = QuoteEffect::default();
        let mut from = 0;
        let lead = |byte| matches!(byte, b'"' | b'\'' | 0xC2 | 0xE2 | 0xE3);
        let quote = |c| {
            matches!(
                c,
                '"' | '\''
                    | '“'
                    | '”'
                    | '‘'
                    | '’'
                    | '«'
                    | '»'
                    | '„'
                    | '‚'
                    | '‹'
                    | '›'
                    | '「'
                    | '」'
                    | '『'
                    | '』'
            )
        };
        // Whether a „ or ‚ is open, so the “ or ‘ that closes German quotes is not read as opening.
        let (mut low_double, mut low_single) = (false, false);
        while let Some((at, mark)) = super::find(text, from, lead, quote) {
            let after = at + mark.len_utf8();
            from = after;
            let left = text[..at].chars().next_back();
            let right = text[after..].chars().next();
            if left == Some('\\') {
                continue;
            }
            let single = matches!(mark, '\'' | '‘' | '’');
            if single
                && ((left.is_some_and(char::is_alphanumeric) && right.is_some_and(char::is_alphanumeric))
                    || matches!(mark, '\'' | '‘') && elision(&text[after..]))
            {
                continue;
            }
            let (bit, opening) = match mark {
                '“' if low_double => (1, false),
                '“' => (1, true),
                '”' => (1, false),
                '„' => (1, true),
                '«' | '»' => (2, guillemet_opens(mark, left, right)),
                '‘' if low_single => (4, false),
                '‘' => (4, true),
                '’' => (4, false),
                '‚' => {
                    let opens = left.is_none_or(|c| c.is_whitespace() || "([{—–:‘“«„".contains(c))
                        && right.is_some_and(char::is_alphabetic);
                    if !opens {
                        continue;
                    }
                    (4, true)
                }
                '‹' | '›' => (32, guillemet_opens(mark, left, right)),
                '「' => (64, true),
                '」' => (64, false),
                '『' => (128, true),
                '』' => (128, false),
                _ => (
                    if single { 8 } else { 16 },
                    left.is_none_or(|c| c.is_whitespace() || "([{—–:‘“«".contains(c))
                        && right.is_some_and(|c| !c.is_whitespace() && !".,;:!?)]}".contains(c)),
                ),
            };
            match mark {
                '„' => low_double = true,
                '“' | '”' => low_double = false,
                '‚' => low_single = true,
                '‘' | '’' => low_single = false,
                _ => {}
            }
            effect.record(bit, opening);
            events.push(QuoteEvent { after, effect });
        }
        Self(events)
    }

    pub(crate) fn exit(&self, entry: QuoteState) -> QuoteState {
        self.effect().apply(entry)
    }

    pub(crate) fn effect(&self) -> QuoteEffect {
        self.0.last().map_or_else(QuoteEffect::default, |event| event.effect)
    }

    pub(crate) fn contains(&self, entry: QuoteState, at: usize) -> bool {
        let index = self.0.partition_point(|event| event.after <= at);
        let state = if index == 0 { entry } else { self.0[index - 1].effect.apply(entry) };
        state.0 != 0
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.0.capacity() * size_of::<QuoteEvent>()
    }
}

/// Whether a guillemet opens, by what stands on each side, since German and Danish write »…« and
/// Swedish »…». A mark spaced on both sides or on neither opens if it points right, as French « … » does.
fn guillemet_opens(mark: char, left: Option<char>, right: Option<char>) -> bool {
    let opening = left.is_none_or(|c| c.is_whitespace() || "([{—–:‘“„«‹".contains(c))
        && right.is_some_and(|c| c.is_alphanumeric() || "([{¿¡'\"‘“„‚‹«—–…".contains(c));
    let closing =
        left.is_some_and(|c| !c.is_whitespace()) && right.is_none_or(|c| c.is_whitespace() || !c.is_alphanumeric());
    match (opening, closing) {
        (true, false) => true,
        (false, true) => false,
        _ => matches!(mark, '«' | '‹'),
    }
}

fn elision(after: &str) -> bool {
    ["twas", "tis", "twere", "em", "cause", "til", "round", "bout"].iter().any(|word| {
        after.get(..word.len()).is_some_and(|s| s.eq_ignore_ascii_case(word))
            && after[word.len()..].chars().next().is_none_or(|c| !c.is_alphabetic())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quoted(text: &str, needle: &str) -> bool {
        Quotes::scan(text).contains(QuoteState::default(), text.find(needle).unwrap())
    }

    #[test]
    fn corner_brackets_and_low_quotes_open_and_close() {
        for (text, inside, outside) in [
            ("他说「你好」然后走了", "你好", "然后"),
            ("他说『你好』然后走了", "你好", "然后"),
            ("Er sagte „Hallo“ und ging.", "Hallo", "und"),
            ("Powiedział „cześć” i wyszedł.", "cześć", "wyszedł"),
            ("Il dit ‹oui› puis partit.", "oui", "puis"),
            ("Er sagte ‚Hallo‘ und ging.", "Hallo", "und"),
        ] {
            assert!(quoted(text, inside), "{text}");
            assert!(!quoted(text, outside), "{text}");
        }
        // A ‚ that is a comma lookalike opens nothing.
        let text = "eins‚ zwei‚drei";
        assert!(!quoted(text, "zwei") && !quoted(text, "drei"));
    }

    #[test]
    fn guillemets_open_and_close_by_what_surrounds_them() {
        for (text, inside, outside) in [
            ("»Hallo«, sagte er. Er ging.", "Hallo", "ging"),
            ("Er sagte »nein ›nie‹« und ging.", "nie", "ging"),
            ("»Hej», sa han. Han gick.", "Hej", "gick"),
            ("« Bonjour », dit-il. Il partit.", "Bonjour", "partit"),
            ("«Ciao», disse. Poi uscì.", "Ciao", "uscì"),
        ] {
            assert!(quoted(text, inside), "{text}");
            assert!(!quoted(text, outside), "{text}");
        }
    }

    #[test]
    fn english_quotes_still_open_on_curly_open_marks() {
        let text = "She said “hi” and ‘bye’ twice.";
        assert!(quoted(text, "hi") && quoted(text, "bye") && !quoted(text, "twice"));
    }
}
