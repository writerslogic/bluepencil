use std::io::{Cursor, Read};

use anyhow::{Context as _, Result, bail};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use super::{MAX_XML_BYTES, attr, escape_markdown, xml_reference, xml_text};

/// Elements inside the body that are not its running text.
const SKIPPED: [&str; 8] =
    ["annotation", "bibliography", "forms", "note", "table", "table-of-content", "tracked-changes", "frame"];

/// Reads `content.xml` as Markdown, the way a `.docx` is read.
pub fn extract(bytes: &[u8]) -> Result<String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).context("not a valid .odt (zip) archive")?;
    let entry = archive.by_name("content.xml").context("missing content.xml in .odt archive")?;
    let mut xml = String::new();
    entry.take(MAX_XML_BYTES as u64 + 1).read_to_string(&mut xml).context("reading content.xml")?;
    if xml.len() > MAX_XML_BYTES {
        bail!("content.xml exceeds the 64 MiB import limit");
    }
    render(&xml)
}

fn render(xml: &str) -> Result<String> {
    let mut reader = Reader::from_str(xml);
    let mut out: Vec<String> = Vec::new();
    let mut paragraph: Option<(String, String)> = None;
    let mut in_body = false;
    let mut skipped = 0usize;
    let mut starts_item = false;
    loop {
        let event = reader.read_event().context("parsing content.xml")?;
        match event {
            Event::Eof => break,
            Event::Start(e) => {
                let name = e.local_name();
                let name = name.as_ref();
                if skipped > 0 || SKIPPED.contains(&name) {
                    skipped += 1;
                    continue;
                }
                match name {
                    "text" if e.name().as_ref().starts_with("office:") => in_body = true,
                    "list-item" => starts_item = true,
                    "h" if in_body => {
                        let level = attr(&e, "outline-level")?.and_then(|n| n.parse().ok()).unwrap_or(1usize);
                        paragraph = Some((format!("{} ", "#".repeat(level.clamp(1, 6))), String::new()));
                    }
                    "p" if in_body => {
                        let marker = if std::mem::take(&mut starts_item) { "- " } else { "" };
                        paragraph = Some((marker.into(), String::new()));
                    }
                    _ => blank(&e, &mut paragraph),
                }
            }
            Event::Empty(e) if skipped == 0 => blank(&e, &mut paragraph),
            Event::End(_) if skipped > 0 => skipped -= 1,
            Event::End(e) => {
                if matches!(e.local_name().as_ref(), "p" | "h")
                    && let Some((marker, text)) = paragraph.take()
                    && !text.trim().is_empty()
                {
                    out.push(format!("{marker}{}", escape_markdown(text.trim())));
                }
            }
            _ if skipped > 0 => {}
            Event::Text(t) => push(&mut paragraph, &xml_text(&t)?),
            Event::GeneralRef(reference) => push(&mut paragraph, &xml_reference(&reference)?),
            Event::CData(text) => push(&mut paragraph, text.as_ref()),
            _ => {}
        }
    }
    if !in_body {
        bail!(".odt file has no text body");
    }
    Ok(out.join("\n\n"))
}

fn push(paragraph: &mut Option<(String, String)>, text: &str) {
    if let Some((_, body)) = paragraph {
        body.push_str(text);
    }
}

/// Spaces, tabs, and line breaks are elements of their own.
fn blank(e: &BytesStart<'_>, paragraph: &mut Option<(String, String)>) {
    if matches!(e.local_name().as_ref(), "s" | "tab" | "line-break") {
        push(paragraph, " ");
    }
}
