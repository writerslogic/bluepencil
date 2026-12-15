use std::path::PathBuf;

use anyhow::{Result, bail};

use crate::cli::{Input, SplitArgs};
use crate::context::Context;

const MAX_SLUG_CHARS: usize = 60;

fn slug(title: &str) -> String {
    let mut out = String::new();
    let mut last_was_dash = true;
    for c in title.chars() {
        if out.chars().count() >= MAX_SLUG_CHARS {
            break;
        }
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
            last_was_dash = false;
        } else if !last_was_dash {
            out.push('-');
            last_was_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() { "untitled".to_string() } else { out }
}

pub fn run(ctx: &Context, args: &SplitArgs) -> Result<()> {
    let docs = ctx.mechanical_documents(&Input { files: vec![args.path.clone()] })?;
    let [doc] = docs.as_slice() else {
        bail!("split takes exactly one file, matched {}", docs.len());
    };

    let headings: Vec<_> = doc.headings.iter().filter(|h| h.level == args.level).collect();
    if headings.is_empty() {
        bail!("no level-{} headings found in {}", args.level, args.path);
    }

    let source_path = PathBuf::from(&args.path);
    let ext = source_path.extension().and_then(|e| e.to_str()).unwrap_or("txt");
    let out_dir = args.out.clone().unwrap_or_else(|| {
        source_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join(source_path.file_stem().and_then(|s| s.to_str()).unwrap_or("split"))
    });
    std::fs::create_dir_all(&out_dir)?;

    let width = headings.len().to_string().len();
    let preamble = &doc.source[..headings[0].span.start];
    if !preamble.trim().is_empty() {
        let path = out_dir.join(format!("{:0width$}-preamble.{ext}", 0, width = width));
        std::fs::write(&path, preamble)?;
        println!("{}", path.display());
    }
    for (i, heading) in headings.iter().enumerate() {
        let end = headings.get(i + 1).map_or(doc.source.len(), |h| h.span.start);
        let chunk = &doc.source[heading.span.start..end];
        let filename = format!("{:0width$}-{}.{ext}", i + 1, slug(&heading.title), width = width);
        let path = out_dir.join(&filename);
        std::fs::write(&path, chunk)?;
        println!("{}", path.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{MAX_SLUG_CHARS, slug};

    #[test]
    fn slugs() {
        let cases = [
            ("Chapter Two: The Middle!", "chapter-two-the-middle"),
            ("  -- Foo --  ", "foo"),
            ("***", "untitled"),
            ("", "untitled"),
            ("Caf\u{e9} \u{4f60}\u{597d}", "caf\u{e9}-\u{4f60}\u{597d}"),
        ];
        for (title, expected) in cases {
            assert_eq!(slug(title), expected, "{title:?}");
        }
    }

    #[test]
    fn long_titles_are_bounded_without_a_trailing_dash() {
        let title = "word ".repeat(40);
        let slug = slug(&title);
        assert!(slug.chars().count() <= MAX_SLUG_CHARS);
        assert!(!slug.ends_with('-') && slug.starts_with("word-word"));
    }
}
