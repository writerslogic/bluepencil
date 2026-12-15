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
        let lead = |byte| matches!(byte, b'"' | b'\'' | 0xC2 | 0xE2);
        let quote = |c| matches!(c, '"' | '\'' | '“' | '”' | '‘' | '’' | '«' | '»');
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
                '“' => (1, true),
                '”' => (1, false),
                '«' => (2, true),
                '»' => (2, false),
                '‘' => (4, true),
                '’' => (4, false),
                _ => (
                    if single { 8 } else { 16 },
                    left.is_none_or(|c| c.is_whitespace() || "([{—–:‘“«".contains(c))
                        && right.is_some_and(|c| !c.is_whitespace() && !".,;:!?)]}".contains(c)),
                ),
            };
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

fn elision(after: &str) -> bool {
    ["twas", "tis", "twere", "em", "cause", "til", "round", "bout"].iter().any(|word| {
        after.get(..word.len()).is_some_and(|s| s.eq_ignore_ascii_case(word))
            && after[word.len()..].chars().next().is_none_or(|c| !c.is_alphabetic())
    })
}
