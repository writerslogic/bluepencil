use std::io::Write;
use std::process::Command;

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

#[test]
fn count_reads_native_writing_files_through_cli() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("scene.fdx"), r#"<FinalDraft><Content><Paragraph Type="Action"><Text>She walked home.</Text></Paragraph></Content></FinalDraft>"#).unwrap();
    std::fs::write(
        dir.path().join("notes.tbx"),
        r#"<tinderbox><item><attribute name="Name">Scene</attribute><text>She walked home.</text></item></tinderbox>"#,
    )
    .unwrap();

    let zip_file = std::fs::File::create(dir.path().join("sheet.ulyz")).unwrap();
    let mut zip = ZipWriter::new(zip_file);
    zip.start_file("Sheet.ulysses/Contents.xml", SimpleFileOptions::default()).unwrap();
    zip.write_all(br#"<sheet><string><p>She walked home.</p></string></sheet>"#).unwrap();
    zip.finish().unwrap();

    let project = dir.path().join("novel.scriv");
    std::fs::create_dir_all(project.join("Files/Data/ONE")).unwrap();
    std::fs::write(project.join("novel.scrivx"), r#"<ScrivenerProject><Binder><BinderItem Type="DraftFolder" UUID="DRAFT"><Title>Draft</Title><Children><BinderItem Type="Text" UUID="ONE"><Title>Chapter</Title></BinderItem></Children></BinderItem></Binder></ScrivenerProject>"#).unwrap();
    std::fs::write(project.join("Files/Data/ONE/content.rtf"), br#"{\rtf1\ansi She walked home.}"#).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_bluepencil"))
        .current_dir(dir.path())
        .args(["--json", "count", "scene.fdx", "notes.tbx", "sheet.ulyz", "novel.scriv"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["total"]["words"], 12);

    let globbed = Command::new(env!("CARGO_BIN_EXE_bluepencil"))
        .current_dir(dir.path())
        .args(["--json", "count", "**/*"])
        .output()
        .unwrap();
    assert!(globbed.status.success(), "{}", String::from_utf8_lossy(&globbed.stderr));
    let result: serde_json::Value = serde_json::from_slice(&globbed.stdout).unwrap();
    assert_eq!(result["total"]["words"], 12);
}

fn archive(path: &std::path::Path, entries: &[(&str, &str)]) {
    let mut zip = ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, body) in entries {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

fn json(dir: &std::path::Path, args: &[&str]) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_bluepencil")).current_dir(dir).arg("--json").args(args).output();
    let output = output.unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn epub_follows_the_spine_and_skips_the_contents_page() {
    let dir = tempfile::tempdir().unwrap();
    let page = |title: &str, text: &str| {
        format!(
            "<?xml version=\"1.0\"?><html><head><title>x</title></head><body><h1>{title}</h1><p>{text}</p></body></html>"
        )
    };
    archive(
        &dir.path().join("book.epub"),
        &[
            ("OEBPS/b.xhtml", &page("Two", "It rained.")),
            ("OEBPS/a%20b.xhtml", "unused"),
            ("OEBPS/a b.xhtml", &page("One", "She didn&#8217;t walk home.")),
            ("OEBPS/nav.xhtml", &page("Contents", "One Two")),
            (
                "META-INF/container.xml",
                r#"<container><rootfiles><rootfile full-path="OEBPS/book.opf"/></rootfiles></container>"#,
            ),
            (
                "OEBPS/book.opf",
                r#"<package><manifest>
                <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
                <item id="two" href="b.xhtml" media-type="application/xhtml+xml"/>
                <item id="one" href="a%20b.xhtml" media-type="application/xhtml+xml"/>
                <item id="css" href="s.css" media-type="text/css"/>
                </manifest><spine><itemref idref="nav"/><itemref idref="one"/><itemref idref="two"/><itemref idref="one"/></spine></package>"#,
            ),
        ],
    );
    let outline = json(dir.path(), &["outline", "book.epub"]).to_string();
    assert!(outline.find("One").unwrap() < outline.find("Two").unwrap() && !outline.contains("Contents"), "{outline}");
    assert_eq!(json(dir.path(), &["count", "book.epub"])["total"]["words"], 6);
}

#[test]
fn odt_and_rtf_keep_headings_and_literal_punctuation() {
    let dir = tempfile::tempdir().unwrap();
    archive(
        &dir.path().join("draft.odt"),
        &[(
            "content.xml",
            r##"<office:document-content><office:body><office:text><text:tracked-changes><text:p>Cut words.</text:p></text:tracked-changes>
            <text:h text:outline-level="1">One</text:h><text:p>She<text:s text:c="2"/>walked &amp; *sang*<text:note><text:note-body><text:p>A note.</text:p></text:note-body></text:note>.</text:p>
            <text:p># not a heading</text:p></office:text></office:body></office:document-content>"##,
        )],
    );
    std::fs::write(
        dir.path().join("draft.rtf"),
        r"{\rtf1\ansi\pard\outlinelevel0 One\par\pard She walked & *sang*{\footnote A note.}.\par # not a heading\par}",
    )
    .unwrap();
    for file in ["draft.odt", "draft.rtf"] {
        let counts = json(dir.path(), &["count", file]);
        assert_eq!((&counts["total"]["words"], &counts["total"]["paragraphs"]), (&6.into(), &2.into()), "{file}");
        assert!(json(dir.path(), &["outline", file]).to_string().contains("One"));
    }
}
