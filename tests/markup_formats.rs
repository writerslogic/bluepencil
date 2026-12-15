use bluepencil::{Document, Format};

fn words(doc: &Document) -> Vec<&str> {
    doc.words().map(|w| w.lower.as_str()).collect()
}

fn paragraphs(doc: &Document) -> Vec<String> {
    doc.paragraphs
        .iter()
        .map(|p| {
            let text = p.span.slice(&doc.prose).replace(['\u{AD}', '\u{2060}'], "");
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        })
        .collect()
}

#[test]
fn html_keeps_prose_and_its_offsets() {
    let source = "<!DOCTYPE html><html><head><title>Not prose</title><style>p > a { color: red }</style></head><body>\
        <h1>Chapter <em>One</em></h1><p>It didn&rsquo;t un<b>believ</b>ably rain.</p><p class=\"a>b\">&ldquo;Go,&rdquo; \
        said Zo&eacute;.<sup>1</sup></p><!-- <p>hidden</p> --><pre>let x;</pre><blockquote><p>Old words.</p></blockquote>\
        <aside epub:type=\"footnote\"><p>A note.</p></aside><p>The caf&#xE9; at 5 < 6 &amp; on.<br/>Next line.</p></body></html>";
    let doc = Document::parse("page.html", source, Format::Html);
    assert_eq!(doc.prose.len(), source.len());
    assert_eq!(
        paragraphs(&doc),
        ["It didn’t unbelievably rain.", "“Go,” said Zoé.", "Old words.", "The café at 5 < 6 & on. Next line."]
    );
    assert!(words(&doc).starts_with(&["it", "didn't", "unbelievably", "rain", "go", "said", "zoé"]));
    assert_eq!((doc.headings[0].level, doc.headings[0].title.as_str()), (1, "Chapter One"));
    let rain = doc.words().find(|w| w.lower.as_str() == "rain").unwrap();
    assert_eq!(doc.text(rain.span), "rain");
    assert_eq!(doc.text(doc.words().nth(1).unwrap().span), "didn&rsquo;t");
}

#[test]
fn latex_keeps_prose_and_its_offsets() {
    let source = "\\documentclass{book}\n\\title{Not prose}\n\\begin{document}\n\\chapter{The \\emph{Long} Road}\n\
        ``It didn't rain,'' said Zo\\\"e~Hart.\\footnote{A \\{note\\}.} She \\textbf{unlikely} cost 5\\% more\\cite[p.~2]{key}.\n\
        % a comment\nStill the same paragraph, where $x = y$ holds.\n\n\\begin{equation}\nE = mc^2\n\\end{equation}\n\
        \\begin{quote}Old words.\\end{quote}\n\\begin{itemize}\n\\item First thing.\n\\item Second thing.\n\\end{itemize}\n\
        An \\enquote{odd} na\\\"{\\i}ve caf\\'e\\ldots{} \\LaTeX{} file.\n\\end{document}\nTrailing junk.\n";
    let doc = Document::parse("book.tex", source, Format::Latex);
    assert_eq!(doc.prose.len(), source.len());
    let text = paragraphs(&doc);
    assert_eq!(text.len(), 5, "{text:?}");
    assert!(text[0].starts_with("\"It didn't rain,\" said Zoe\u{308} Hart."), "{text:?}");
    assert!(text[0].ends_with("Still the same paragraph, where holds."), "{text:?}");
    assert_eq!(text[1..4], ["Old words.", "First thing.", "Second thing."]);
    assert!(words(&doc).contains(&"unlikely") && !words(&doc).contains(&"note"));
    assert!(text[4].contains("\"odd\"") && text[4].contains("LaTeX"), "{text:?}");
    assert_eq!((doc.headings[0].level, doc.headings[0].title.as_str()), (1, "The Long Road"));
    let hart = doc.words().find(|w| w.lower.as_str() == "hart").unwrap();
    assert_eq!(doc.text(hart.span), "Hart");
}

#[test]
fn broken_markup_never_moves_an_offset() {
    let pieces = [
        "<",
        ">",
        "&",
        ";",
        "</",
        "<p>",
        "</p>",
        "<em>",
        "</em>",
        "<sup>",
        "</sup>",
        "<h2>",
        "</h2>",
        "<!--",
        "-->",
        "\"",
        "'",
        "&eacute;",
        "&#8217;",
        "&#0;",
        "é",
        "“",
        "\n",
        "\n\n",
        " ",
        "word",
        "\\",
        "{",
        "}",
        "$",
        "%",
        "``",
        "''",
        "~",
        "[",
        "]",
        "\\'",
        "\\section",
        "\\begin{quote}",
        "\\end{quote}",
        "\\begin{verbatim}",
        "\\footnote{",
        "\\enquote{",
        "\\ldots",
        "\\(",
        "<script>",
        "</script>",
        "<blockquote>",
        "</blockquote>",
        "<br/>",
        "\\c",
        "日本",
        "\\\\",
        "-",
    ];
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    for _ in 0..4000 {
        let mut source = String::new();
        for _ in 0..24 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            source.push_str(pieces[state as usize % pieces.len()]);
        }
        for format in [Format::Html, Format::Latex] {
            let mut doc = Document::mechanical("x", source.clone(), format);
            assert_eq!(doc.prose.len(), source.len(), "{source:?}");
            for span in doc.words().map(|w| w.span).chain(doc.paragraphs.iter().map(|p| p.span)) {
                assert!(source.get(span.start..span.end).is_some(), "{format:?} {source:?} {span:?}");
            }
            doc.replace(bluepencil::Span::new(0, 0), "a ").unwrap();
            let fresh = Document::mechanical("x", format!("a {source}"), format);
            assert_eq!(doc.prose, fresh.prose);
        }
    }
}
