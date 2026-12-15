use crate::common::bluepencil;
use std::path::PathBuf;

#[test]
fn genre_preset_matches_the_checked_in_example() {
    for (genre, example) in [
        ("novel", "examples/novel/bluepencil.toml"),
        ("essay", "examples/essay/bluepencil.toml"),
        ("screenplay", "examples/screenplay/bluepencil.toml"),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();

        let output =
            bluepencil().current_dir(dir).args(["init", "--genre", genre]).output().expect("running bluepencil");
        assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));

        let written = std::fs::read_to_string(dir.join("bluepencil.toml")).unwrap();
        let expected = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(example)).unwrap();
        assert_eq!(written, expected, "init --genre {genre} drifted from {example}");
    }
}

#[test]
fn no_genre_writes_the_generic_template() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();

    let output = bluepencil().current_dir(dir).arg("init").output().expect("running bluepencil");
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));

    let written = std::fs::read_to_string(dir.join("bluepencil.toml")).unwrap();
    assert!(written.contains("Every setting is optional"), "expected the generic template, got:\n{written}");
}
