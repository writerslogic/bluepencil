use std::process::Command;

#[test]
fn split_keeps_the_preamble_and_every_chapter() {
    let dir = tempfile::tempdir().unwrap();
    let source = "Dedication line.\n\n# One\n\nFirst.\n\n# Two\n\nSecond.\n";
    std::fs::write(dir.path().join("book.md"), source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_bluepencil"))
        .current_dir(dir.path())
        .args(["split", "book.md", "--out", "out"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));

    let read = |name: &str| std::fs::read_to_string(dir.path().join("out").join(name)).unwrap();
    let parts = [read("0-preamble.md"), read("1-one.md"), read("2-two.md")];
    assert_eq!(parts.concat(), source);
}

#[test]
fn split_without_matching_headings_fails_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("book.md"), "No headings here.\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_bluepencil"))
        .current_dir(dir.path())
        .args(["split", "book.md", "--out", "out"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!dir.path().join("out").exists());
}
