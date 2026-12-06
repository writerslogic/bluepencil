use std::process::Command;

mod common;
use common::git;

#[test]
fn reports_word_count_change_since_a_commit() {
    let workspace = tempfile::tempdir().unwrap();
    let dir = workspace.path().to_path_buf();
    let chapters = dir.join("chapters");
    std::fs::create_dir_all(&chapters).unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["config", "user.email", "test@example.com"]);
    git(&dir, &["config", "user.name", "Test"]);

    std::fs::write(chapters.join("one.md"), "One two three four five.\n").unwrap();
    git(&dir, &["add", "chapters/one.md"]);
    git(&dir, &["commit", "-q", "-m", "first"]);

    std::fs::write(chapters.join("one.md"), "One two three four five six seven eight nine ten.\n").unwrap();
    git(&dir, &["add", "chapters/one.md"]);
    git(&dir, &["commit", "-q", "-m", "second"]);

    // Glob on Windows yields native-separator paths, which once mismatched git-relative ones.
    let output = Command::new(env!("CARGO_BIN_EXE_bluepencil"))
        .current_dir(&dir)
        .args(["--json", "progress", "--since", "HEAD~1", "chapters/*.md"])
        .output()
        .expect("running bluepencil");
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["total_before"], 5);
    assert_eq!(json["total_after"], 10);
    assert_eq!(json["total_change"], 5);
}

#[test]
fn reports_zero_before_for_a_file_that_did_not_exist_yet() {
    let workspace = tempfile::tempdir().unwrap();
    let dir = workspace.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["config", "user.email", "test@example.com"]);
    git(&dir, &["config", "user.name", "Test"]);

    std::fs::write(dir.join(".gitkeep"), "").unwrap();
    git(&dir, &["add", ".gitkeep"]);
    git(&dir, &["commit", "-q", "-m", "empty"]);

    std::fs::write(dir.join("chapter.md"), "One two three.\n").unwrap();
    git(&dir, &["add", "chapter.md"]);
    git(&dir, &["commit", "-q", "-m", "add chapter"]);

    let output = Command::new(env!("CARGO_BIN_EXE_bluepencil"))
        .current_dir(&dir)
        .args(["--json", "progress", "--since", "HEAD~1", "chapter.md"])
        .output()
        .expect("running bluepencil");
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["total_before"], 0);
    assert_eq!(json["total_after"], 3);
}

#[test]
fn resolves_project_files_when_run_from_an_unrelated_subdirectory() {
    let workspace = tempfile::tempdir().unwrap();
    let dir = workspace.path().to_path_buf();
    let chapters = dir.join("chapters");
    let other = dir.join("other");
    std::fs::create_dir_all(&chapters).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["config", "user.email", "test@example.com"]);
    git(&dir, &["config", "user.name", "Test"]);

    // Running from `other/` makes `doc.name` absolute and exercises the parent-prefix fallback.
    std::fs::write(dir.join("bluepencil.toml"), "project.files = [\"chapters/*.md\"]\n").unwrap();
    std::fs::write(chapters.join("one.md"), "One two three.\n").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "first"]);

    std::fs::write(chapters.join("one.md"), "One two three four five.\n").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "second"]);

    let output = Command::new(env!("CARGO_BIN_EXE_bluepencil"))
        .current_dir(&other)
        .args(["--json", "progress", "--since", "HEAD~1"])
        .output()
        .expect("running bluepencil");
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["total_before"], 3);
    assert_eq!(json["total_after"], 5);
}

#[test]
fn follows_a_rename_instead_of_reporting_the_file_as_brand_new() {
    let workspace = tempfile::tempdir().unwrap();
    let dir = workspace.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["config", "user.email", "test@example.com"]);
    git(&dir, &["config", "user.name", "Test"]);

    // Fifty lines plus one added keeps old.md and new.md above git's rename similarity.
    let body: String = (1..=50).map(|n| format!("word{n} ")).collect();
    std::fs::write(dir.join("old.md"), &body).unwrap();
    git(&dir, &["add", "old.md"]);
    git(&dir, &["commit", "-q", "-m", "first"]);

    git(&dir, &["mv", "old.md", "new.md"]);
    let extended = format!("{body}word51 ");
    std::fs::write(dir.join("new.md"), &extended).unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "rename and extend"]);

    let output = Command::new(env!("CARGO_BIN_EXE_bluepencil"))
        .current_dir(&dir)
        .args(["--json", "progress", "--since", "HEAD~1", "new.md"])
        .output()
        .expect("running bluepencil");
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["total_before"], 50, "the rename should carry the before-count, not report 0: {json}");
    assert_eq!(json["total_after"], 51);
}

#[test]
fn compares_two_historical_points_for_a_file_since_deleted() {
    let workspace = tempfile::tempdir().unwrap();
    let dir = workspace.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["config", "user.email", "test@example.com"]);
    git(&dir, &["config", "user.name", "Test"]);

    std::fs::write(dir.join("chapter.md"), "One two three.\n").unwrap();
    git(&dir, &["add", "chapter.md"]);
    git(&dir, &["commit", "-q", "-m", "first"]);

    std::fs::write(dir.join("chapter.md"), "One two three four five.\n").unwrap();
    git(&dir, &["add", "chapter.md"]);
    git(&dir, &["commit", "-q", "-m", "second"]);

    std::fs::remove_file(dir.join("chapter.md")).unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "delete"]);

    // The file is absent on disk, so `--until` must resolve both endpoints from git.
    let output = Command::new(env!("CARGO_BIN_EXE_bluepencil"))
        .current_dir(&dir)
        .args(["--json", "progress", "--since", "HEAD~2", "--until", "HEAD~1", "chapter.md"])
        .output()
        .expect("running bluepencil");
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["total_before"], 3);
    assert_eq!(json["total_after"], 5);
}

#[test]
fn resolves_a_relative_path_containing_dot_dot() {
    let workspace = tempfile::tempdir().unwrap();
    let dir = workspace.path().to_path_buf();
    let chapters = dir.join("chapters");
    std::fs::create_dir_all(&chapters).unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["config", "user.email", "test@example.com"]);
    git(&dir, &["config", "user.name", "Test"]);

    std::fs::write(dir.join("chapter.md"), "One two three.\n").unwrap();
    git(&dir, &["add", "chapter.md"]);
    git(&dir, &["commit", "-q", "-m", "first"]);

    std::fs::write(dir.join("chapter.md"), "One two three four five.\n").unwrap();
    git(&dir, &["add", "chapter.md"]);
    git(&dir, &["commit", "-q", "-m", "second"]);

    // `git show` does not normalize `..`; the path must resolve via the parent's git prefix or the file reads as new.
    let output = Command::new(env!("CARGO_BIN_EXE_bluepencil"))
        .current_dir(&chapters)
        .args(["--json", "progress", "--since", "HEAD~1", "../chapter.md"])
        .output()
        .expect("running bluepencil");
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["total_before"], 3);
    assert_eq!(json["total_after"], 5);
}

#[test]
fn scopes_to_changed_lines_when_run_from_an_unrelated_subdirectory() {
    let workspace = tempfile::tempdir().unwrap();
    let dir = workspace.path().to_path_buf();
    let chapters = dir.join("chapters");
    let other = dir.join("other");
    std::fs::create_dir_all(&chapters).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["config", "user.email", "test@example.com"]);
    git(&dir, &["config", "user.name", "Test"]);

    // Running from `other/` makes `doc.name` absolute; it must still resolve against the repo root.
    std::fs::write(dir.join("bluepencil.toml"), "project.files = [\"chapters/*.md\"]\n\n[check]\nmax_cliches = 0\n")
        .unwrap();
    std::fs::write(chapters.join("one.md"), "One two three.\n").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "first"]);

    std::fs::write(chapters.join("one.md"), "One two three. At the end of the day, four.\n").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "second"]);

    let output = Command::new(env!("CARGO_BIN_EXE_bluepencil"))
        .current_dir(&other)
        .args(["--json", "check", "--since", "HEAD~1"])
        .output()
        .expect("running bluepencil");

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["passed"], false, "expected the new cliche on the changed line to fail the check: {json}");
    assert!(!output.status.success());

    let root_output = Command::new(env!("CARGO_BIN_EXE_bluepencil"))
        .current_dir(&dir)
        .args(["--json", "check", "--since", "HEAD~1"])
        .output()
        .expect("running bluepencil");
    let root_json: serde_json::Value = serde_json::from_slice(&root_output.stdout).unwrap();
    assert_eq!(root_json["passed"], false, "root run must also flag the cliche: {root_json}");
    assert_eq!(root_json["violations"][0]["rule"], json["violations"][0]["rule"]);
}
