use crate::document::Paragraph;
use crate::span::Span;

/// Splits on blank lines and on forced `breaks` (such as list items).
pub fn split(text: &str, breaks: &[usize]) -> Vec<Paragraph> {
    let mut out = Vec::new();
    let mut current: Option<Span> = None;
    let mut offset = 0;
    let flush = |cur: &mut Option<Span>, out: &mut Vec<Paragraph>| {
        if let Some(s) = cur.take() {
            out.push(Paragraph::unsegmented(s));
        }
    };

    for line in text.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        if line.trim().is_empty() {
            flush(&mut current, &mut out);
            continue;
        }
        let within = &breaks[breaks.partition_point(|&b| b < start)..breaks.partition_point(|&b| b < offset)];
        for (i, piece) in std::iter::once(start).chain(within.iter().copied()).enumerate() {
            if i > 0 {
                flush(&mut current, &mut out);
            }
            let text = &text[piece..within.get(i).copied().unwrap_or(offset)];
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lead = piece + (text.len() - text.trim_start().len());
            let tail = lead + trimmed.len();
            match current.as_mut() {
                Some(s) => s.end = tail,
                None => current = Some(Span::new(lead, tail)),
            }
        }
    }
    flush(&mut current, &mut out);
    out
}
