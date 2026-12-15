use std::collections::HashMap;
use std::io::{Cursor, Read};

use anyhow::{Context as _, Result, bail};
use quick_xml::Reader;
use quick_xml::events::Event;

use super::{MAX_XML_BYTES, attr};

type Archive<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

/// The book's XHTML documents in reading order, joined into one.
pub fn extract(bytes: &[u8]) -> Result<String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).context("not a valid .epub (zip) archive")?;
    let mut budget = MAX_XML_BYTES;
    let container = entry(&mut archive, "META-INF/container.xml", &mut budget)?;
    let package = package_path(&container)?;
    let opf = entry(&mut archive, &package, &mut budget)?;
    let folder = package.rsplit_once('/').map_or("", |(folder, _)| folder);
    let mut out = String::new();
    for href in reading_order(&opf)? {
        out.push_str(&entry(&mut archive, &resolve(folder, &href), &mut budget)?);
        out.push_str("\n\n");
    }
    if out.is_empty() {
        bail!("EPUB has no readable documents in its spine");
    }
    Ok(out)
}

/// Reads one entry, charging it to the import limit shared by the whole archive.
fn entry(archive: &mut Archive<'_>, name: &str, budget: &mut usize) -> Result<String> {
    let file = archive.by_name(name).with_context(|| format!("EPUB has no `{name}`"))?;
    let mut bytes = Vec::new();
    file.take(*budget as u64 + 1).read_to_end(&mut bytes).with_context(|| format!("reading `{name}`"))?;
    *budget = budget.checked_sub(bytes.len()).context("EPUB exceeds the 64 MiB import limit")?;
    String::from_utf8(bytes).with_context(|| format!("`{name}` is not UTF-8; the book may be copy-protected"))
}

fn package_path(container: &str) -> Result<String> {
    let mut reader = Reader::from_str(container);
    loop {
        match reader.read_event().context("parsing EPUB container")? {
            Event::Eof => bail!("EPUB container names no package document"),
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "rootfile" => {
                if let Some(path) = attr(&e, "full-path")? {
                    return Ok(path);
                }
            }
            _ => {}
        }
    }
}

fn reading_order(opf: &str) -> Result<Vec<String>> {
    let mut reader = Reader::from_str(opf);
    let mut documents = HashMap::new();
    let mut order = Vec::new();
    loop {
        match reader.read_event().context("parsing EPUB package document")? {
            Event::Eof => break,
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                "item" => {
                    let contents = attr(&e, "properties")?.is_some_and(|p| p.split_whitespace().any(|p| p == "nav"));
                    let html = attr(&e, "media-type")?.is_some_and(|kind| kind.contains("html"));
                    if let (Some(id), Some(href)) = (attr(&e, "id")?, attr(&e, "href")?)
                        && html
                        && !contents
                    {
                        documents.insert(id, href);
                    }
                }
                "itemref" if attr(&e, "linear")?.as_deref() != Some("no") => order.extend(attr(&e, "idref")?),
                _ => {}
            },
            _ => {}
        }
    }
    // Each document is read once, however often the spine repeats it.
    Ok(order.iter().filter_map(|id| documents.remove(id)).collect())
}

/// An archive path from a percent-encoded link relative to `folder`.
fn resolve(folder: &str, href: &str) -> String {
    let href = href.split(['#', '?']).next().unwrap_or_default();
    let mut decoded = Vec::with_capacity(href.len());
    let mut rest = href.as_bytes();
    while let [byte, tail @ ..] = rest {
        let digits = tail.get(..2).filter(|pair| *byte == b'%' && pair.iter().all(u8::is_ascii_hexdigit));
        let value = digits.and_then(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok());
        decoded.push(value.unwrap_or(*byte));
        rest = if value.is_some() { &tail[2..] } else { tail };
    }
    let path = format!("{folder}/{}", String::from_utf8_lossy(&decoded));
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::resolve;

    #[test]
    fn links_resolve_against_the_package_folder() {
        assert_eq!(resolve("OEBPS", "text/ch%201.xhtml#start"), "OEBPS/text/ch 1.xhtml");
        assert_eq!(resolve("OEBPS/opf", "../text/one.xhtml"), "OEBPS/text/one.xhtml");
        assert_eq!(resolve("", "one%zz%2.xhtml"), "one%zz%2.xhtml");
    }
}
