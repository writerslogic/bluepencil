use std::path::Path;

use crate::common::{Repo, bluepencil, git, json};

fn totals(dir: &Path, args: &[&str]) -> (u64, u64) {
    let (ok, json) = json(dir, &[&["progress"], args].concat());
    assert!(ok, "{json}");
    (json["total_before"].as_u64().unwrap(), json["total_after"].as_u64().unwrap())
}

#[test]
fn progress_counts_change_since_a_commit() {
    let repo = Repo::new();
    repo.write("chapters/one.md", "One two three four five.\n");
    repo.commit();
    repo.write("chapters/one.md", "One two three four five six seven eight nine ten.\n");
    repo.commit();
    // Glob on Windows yields native separators; git paths use `/`.
    assert_eq!(totals(repo.path(), &["--since", "HEAD~1", "chapters/*.md"]), (5, 10));

    repo.write("chapters/two.md", "One two three.\n");
    repo.commit();
    assert_eq!(totals(repo.path(), &["--since", "HEAD~1", "chapters/two.md"]), (0, 3));
}

#[test]
fn progress_resolves_paths_from_a_subdirectory() {
    let repo = Repo::new();
    repo.write("bluepencil.toml", "project.files = [\"chapters/*.md\"]\n");
    repo.write("other/.gitkeep", "");
    repo.write("chapters/one.md", "One two three.\n");
    repo.commit();
    repo.write("chapters/one.md", "One two three four five.\n");
    repo.commit();
    assert_eq!(totals(&repo.path().join("other"), &["--since", "HEAD~1"]), (3, 5));
    // `git show` does not normalize `..`.
    assert_eq!(totals(&repo.path().join("other"), &["--since", "HEAD~1", "../chapters/one.md"]), (3, 5));
}

#[test]
fn progress_follows_renames_and_reads_deleted_files_from_history() {
    let repo = Repo::new();
    // Long enough that one added line keeps git's rename similarity.
    let body: String = (1..=50).map(|n| format!("word{n} ")).collect();
    repo.write("old.md", &body);
    repo.commit();
    git(repo.path(), &["mv", "old.md", "new.md"]);
    repo.write("new.md", &format!("{body}word51 "));
    repo.commit();
    assert_eq!(totals(repo.path(), &["--since", "HEAD~1", "new.md"]), (50, 51), "the rename carries the count");

    std::fs::remove_file(repo.path().join("new.md")).unwrap();
    repo.commit();
    assert_eq!(totals(repo.path(), &["--since", "HEAD~2", "--until", "HEAD~1", "new.md"]), (50, 51));
}

#[test]
fn check_since_scopes_to_changed_lines_from_any_directory() {
    let repo = Repo::new();
    repo.write("bluepencil.toml", "project.files = [\"chapters/*.md\"]\n\n[check]\nmax_cliches = 0\n");
    repo.write("other/.gitkeep", "");
    repo.write("chapters/one.md", "One two three.\n");
    repo.commit();
    repo.write("chapters/one.md", "One two three. At the end of the day, four.\n");
    repo.commit();

    let (ok, from_other) = json(&repo.path().join("other"), &["check", "--since", "HEAD~1"]);
    assert!(!ok && from_other["passed"] == false, "the new cliche on the changed line must fail: {from_other}");
    let (_, from_root) = json(repo.path(), &["check", "--since", "HEAD~1"]);
    assert_eq!(from_root["passed"], false, "{from_root}");
    assert_eq!(from_root["violations"][0]["rule"], from_other["violations"][0]["rule"]);
}

#[test]
fn check_since_keeps_current_hunks_per_file_in_input_order() {
    let repo = Repo::new();
    repo.write("bluepencil.toml", "[check]\nmax_cliches = 0\n");
    repo.write("other/.gitkeep", "");
    let phrase = "At the end of the day,";
    let kept = format!("{phrase} we stayed.");
    repo.write("chapters/海 wind.md", &format!("Rain fell.\n{kept}\nBells rang.\nSnow fell.\n"));
    repo.write("chapters/dry wind.md", &format!("{kept}\nWe ate.\nStars rose.\nWe left.\nWe slept.\nWe woke.\n"));
    repo.write("chapters/cut.md", &format!("{kept}\nWe slept.\n"));
    repo.commit();

    // The first hunk moves the next one down in one file and up in the other.
    repo.write(
        "chapters/海 wind.md",
        &format!("{phrase} rain fell.\n{phrase} it froze.\n{kept}\nBells rang.\n{phrase} snow fell.\n"),
    );
    repo.write(
        "chapters/dry wind.md",
        &format!("{kept}\nStars rose.\n{phrase} we left.\nWe slept.\n{phrase} we woke.\n"),
    );
    repo.write("chapters/cut.md", &format!("{kept}\n"));
    let (ok, report) = json(
        &repo.path().join("other"),
        &["check", "--since", "HEAD", "../chapters/海 wind.md", "../chapters/dry wind.md", "../chapters/cut.md"],
    );
    assert!(!ok && report["passed"] == false, "{report}");
    let violations = report["violations"].as_array().unwrap();
    assert_eq!(violations.len(), 2, "{report}");
    for (row, (file, count)) in violations.iter().zip([("海 wind.md", 3.0), ("dry wind.md", 2.0)]) {
        assert!(Path::new(row["file"].as_str().unwrap()).ends_with(file), "{report}");
        assert_eq!(row["rule"], "cliches (changed lines)");
        assert_eq!(row["actual"], count, "{report}");
    }
}

#[test]
fn check_since_only_decodes_changed_files() {
    let repo = Repo::new();
    repo.write("bluepencil.toml", "project.files = [\"*.md\"]\n[check]\nmax_cliches = 0\n");
    let invalid = repo.path().join("invalid.md");
    std::fs::write(&invalid, b"Old \xff.\n").unwrap();
    repo.write("valid.md", "Rain fell.\n");
    repo.commit();
    repo.write("valid.md", "Snow settled.\n");

    let args = ["check", "--since", "HEAD"];
    let (ok, report) = json(repo.path(), &args);
    assert!(ok, "{report}");
    assert_eq!(report, serde_json::json!({ "passed": true, "violations": [] }));

    std::fs::write(&invalid, b"New line \xff.\n").unwrap();
    let output = bluepencil().current_dir(repo.path()).arg("--json").args(args).output().unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{error}");
    assert!(error.contains("invalid.md") && error.contains("UTF-8"), "{error}");
}
