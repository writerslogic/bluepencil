use super::{Diagnostic, FindingRef, Span, diagnostic_for};
use foldhash::HashSet;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Messages {
    entries: HashSet<Arc<String>>,
    bytes: usize,
}

impl Messages {
    pub(super) fn intern(&mut self, text: &String) -> Arc<String> {
        if let Some(message) = self.entries.get(text) {
            return message.clone();
        }
        let message = Arc::new(text.clone());
        self.bytes += Self::allocation(&message);
        self.entries.insert(message.clone());
        message
    }

    pub(super) fn release(&mut self, message: &Arc<String>) {
        // The set and the finding being discarded are the last two owners.
        if Arc::strong_count(message) == 2 {
            self.entries.remove(message.as_ref());
            self.bytes -= Self::allocation(message);
        }
    }

    fn allocation(message: &String) -> usize {
        message.capacity() + size_of::<String>() + 2 * size_of::<usize>()
    }

    pub(super) fn retained_bytes(&self) -> usize {
        self.bytes + self.entries.capacity() * (size_of::<Arc<String>>() + 1)
    }
}

#[derive(Default)]
pub(super) struct LocalCache {
    pub(super) assessed: u32,
    pub(super) findings: Vec<RelativeFinding>,
}

pub(super) struct RelativeFinding {
    pub(super) id: u64,
    pub(super) message: Arc<String>,
    location: Location,
}

const _: () = assert!(size_of::<RelativeFinding>() <= 32);

enum Location {
    Local { start: u32, end: u32, diagnostic: Diagnostic, variant: u8 },
    Echo { start: u32, len: u16, distance: u32, first_len: u16 },
    Extended(Box<Details>),
}

struct Details {
    rule: &'static str,
    span: Span,
    related: Option<(isize, isize)>,
    replacement: Option<Box<str>>,
}

impl RelativeFinding {
    pub(super) fn new(
        id: u64,
        message: Arc<String>,
        rule: &'static str,
        span: Span,
        related: Option<Span>,
        replacement: Option<String>,
        base: usize,
    ) -> Self {
        let location = if let (None, None, Ok(start), Ok(end)) =
            (related, &replacement, u32::try_from(span.start - base), u32::try_from(span.end - base))
        {
            let diagnostic = diagnostic_for(rule);
            let variant = diagnostic.rules().iter().position(|&r| r == rule).expect("registered rule");
            Location::Local { start, end, diagnostic, variant: u8::try_from(variant).expect("too many rule variants") }
        } else if rule == "echo"
            && replacement.is_none()
            && let Some(first) = related
            && let (Ok(start), Ok(len), Ok(distance), Ok(first_len)) = (
                u32::try_from(span.start - base),
                u16::try_from(span.len()),
                u32::try_from(span.start - first.start),
                u16::try_from(first.len()),
            )
        {
            Location::Echo { start, len, distance, first_len }
        } else {
            Location::Extended(Box::new(Details {
                rule,
                span: Span::new(span.start - base, span.end - base),
                related: related.map(|s| (s.start as isize - base as isize, s.end as isize - base as isize)),
                replacement: replacement.map(String::into_boxed_str),
            }))
        };
        Self { id, message, location }
    }

    pub(super) fn diagnostic(&self) -> Diagnostic {
        match &self.location {
            Location::Local { diagnostic, .. } => *diagnostic,
            Location::Echo { .. } => Diagnostic::Echoes,
            Location::Extended(details) => diagnostic_for(details.rule),
        }
    }

    pub(super) fn retained_bytes(&self) -> usize {
        match &self.location {
            Location::Extended(details) => size_of::<Details>() + details.replacement.as_deref().map_or(0, str::len),
            _ => 0,
        }
    }

    pub(super) fn project(&self, owner: u64, offset: usize) -> FindingRef<'_> {
        let (rule, span, related, replacement) = match self.location {
            Location::Local { start, end, diagnostic, variant } => (
                diagnostic.rules()[variant as usize],
                Span::new(offset + start as usize, offset + end as usize),
                None,
                None,
            ),
            Location::Echo { start, len, distance, first_len } => {
                let start = offset + start as usize;
                let first = start - distance as usize;
                (
                    "echo",
                    Span::new(start, start + len as usize),
                    Some(Span::new(first, first + first_len as usize)),
                    None,
                )
            }
            Location::Extended(ref details) => (
                details.rule,
                Span::new(offset + details.span.start, offset + details.span.end),
                details
                    .related
                    .map(|(start, end)| Span::new(offset.wrapping_add_signed(start), offset.wrapping_add_signed(end))),
                details.replacement.as_deref(),
            ),
        };
        FindingRef { id: self.id, owner, rule, message: &self.message, span, related, replacement }
    }
}
