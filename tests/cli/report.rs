use crate::common::bluepencil;

use crate::common::Repo;

fn run_report(dir: &std::path::Path) -> String {
    let output = bluepencil()
        .current_dir(dir)
        .args(["report", "--json", "one.md"])
        .stdin(std::process::Stdio::null())
        .output()
        .expect("running bluepencil");
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn no_cache_does_not_create_cache_or_gitignore() {
    let workspace = tempfile::tempdir().unwrap();
    let dir = workspace.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("one.md"), "One two three four five.\n").unwrap();

    let output = bluepencil()
        .current_dir(&dir)
        .args(["report", "--json", "--no-cache", "one.md"])
        .stdin(std::process::Stdio::null())
        .output()
        .expect("running bluepencil");
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));
    assert!(!dir.join(".bluepencil-cache").exists());
    assert!(!dir.join(".gitignore").exists());
}

#[test]
fn cached_rerun_on_unchanged_file_reports_identical_output() {
    let workspace = tempfile::tempdir().unwrap();
    let dir = workspace.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("one.md"), "One two three four five. Six seven eight nine ten.\n").unwrap();

    let first = run_report(&dir);
    assert!(dir.join(".bluepencil-cache").is_dir(), "expected the cache dir to be created");
    let second = run_report(&dir);

    assert_eq!(first, second, "a cached rerun on unchanged content must match the first run exactly");
}

#[test]
fn a_cache_entry_from_a_single_file_run_does_not_leak_its_name_into_a_later_multi_file_run() {
    let workspace = tempfile::tempdir().unwrap();
    let dir = workspace.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("solo.md"), "One two three four five six seven.\n").unwrap();
    std::fs::write(dir.join("other.md"), "Eight nine ten.\n").unwrap();

    let output = bluepencil()
        .current_dir(&dir)
        .args(["report", "--json", "solo.md"])
        .stdin(std::process::Stdio::null())
        .output()
        .expect("running bluepencil");
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));

    let output = bluepencil()
        .current_dir(&dir)
        .args(["report", "--json", "solo.md", "other.md"])
        .stdin(std::process::Stdio::null())
        .output()
        .expect("running bluepencil");
    assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));

    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let names: Vec<&str> = json["files"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["solo.md", "other.md"], "cached entry leaked its old label: {json}");
}

#[test]
fn changed_content_invalidates_the_cache() {
    let workspace = tempfile::tempdir().unwrap();
    let dir = workspace.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("one.md"), "One two three four five.\n").unwrap();

    let first = run_report(&dir);

    std::fs::write(dir.join("one.md"), "One two three four five six seven eight nine ten eleven twelve.\n").unwrap();
    let second = run_report(&dir);

    assert_ne!(first, second, "changed content must not be served from a stale cache entry");
}

#[test]
fn report_points_to_revisable_passages_and_escapes_html() {
    let dir = tempfile::tempdir().unwrap();
    let name = "draft&notes.md";
    std::fs::write(dir.path().join(name), "The gravel was cold. The gravel was wet.\n").unwrap();
    let output = bluepencil()
        .current_dir(dir.path())
        .args(["--json", "report", name, "--html", "report.html"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let revision = result["revisions"].as_array().unwrap().iter().find(|item| item["rule"] == "echo").unwrap();
    assert_eq!(revision["file"], name);
    assert_eq!(revision["line"], 1);
    assert!(revision["excerpt"].as_str().unwrap().contains("gravel"));
    let html = std::fs::read_to_string(dir.path().join("report.html")).unwrap();
    assert!(html.contains("draft&amp;notes.md"));
    assert!(!html.contains("draft&notes.md"));
}

#[test]
fn report_limits_repeated_rules_to_surface_varied_observations() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("draft.md"),
        "The gravel was cold. The gravel was wet. The gravel was dark. She looked at the road. She looked at the sky. She looked at the house. It was very quiet.\n",
    )
    .unwrap();
    let output = bluepencil().current_dir(dir.path()).args(["--json", "report", "draft.md"]).output().unwrap();
    assert!(output.status.success());
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let revisions = result["revisions"].as_array().unwrap();
    assert!(revisions.iter().filter(|item| item["rule"] == "echo").count() <= 3);
    assert!(revisions.iter().any(|item| item["rule"] != "echo"));
}

#[test]
fn report_counts_and_shortlists_the_same_narrated_perception() {
    let dir = tempfile::tempdir().unwrap();
    let draft = "The foyer smelled of smoke. The syrup tasted like honey. “I think I know,” she said.\n\n\
                 She noticed the jammed lock.";
    std::fs::write(dir.path().join("draft.md"), draft).unwrap();
    let output =
        bluepencil().current_dir(dir.path()).args(["--json", "report", "draft.md", "--no-cache"]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["total"]["filter"], 1);
    let filters: Vec<_> =
        result["revisions"].as_array().unwrap().iter().filter(|item| item["rule"] == "filter").collect();
    assert_eq!(filters.len(), 1);
    assert_eq!(filters[0]["message"], "noticed");
    assert_eq!(filters[0]["line"], 3);
    assert_eq!(filters[0]["column"], 5);
}

#[test]
fn trend_since_without_html_is_rejected() {
    let repo = Repo::new();
    repo.write("one.md", "One two three.\n");
    repo.commit();
    let output =
        bluepencil().current_dir(repo.path()).args(["report", "--trend-since", "HEAD", "one.md"]).output().unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("--html"));
}

#[test]
fn trend_chart_is_drawn_only_when_asked_for() {
    let repo = Repo::new();
    let mut body = String::from("One two three four five.");
    for i in 0..6 {
        body.push_str(&format!(" word{i}"));
        repo.write("chapters/one.md", &format!("{body}\n"));
        repo.commit();
    }
    let html = |trend: &[&str]| {
        let path = repo.path().join("out.html");
        let output = bluepencil()
            .current_dir(repo.path())
            .args(["report", "--html", "out.html"])
            .args(trend)
            .arg("chapters/one.md")
            .output()
            .expect("running bluepencil");
        assert!(output.status.success(), "stderr: {}", String::from_utf8_lossy(&output.stderr));
        let html = std::fs::read_to_string(path).unwrap();
        assert!(!html.contains("{{trend}}"), "template placeholder leaked into output");
        html
    };
    let with_trend = html(&["--trend-since", "HEAD~5", "--trend-points", "4"]);
    assert!(with_trend.contains("<section><h2>Trend</h2>"), "expected a trend section:\n{with_trend}");
    assert_eq!(with_trend.matches("<polyline").count(), 4, "one word-count line and three flag lines");
    assert!(!html(&[]).contains("<h2>Trend</h2>"));
}
