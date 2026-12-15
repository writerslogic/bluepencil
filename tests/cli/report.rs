use crate::common::bluepencil;

use crate::common::Repo;

#[test]
fn totals_add_up_a_phrase_shared_by_several_files() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, times: usize| {
        let text = (0..times).map(|i| format!("Walker {i} passed the old red barn.\n\n")).collect::<String>();
        std::fs::write(dir.path().join(name), text).unwrap();
    };
    write("a.md", 4);
    write("b.md", 3);
    // Scripts written for 0.4.0 may still pass --no-cache.
    let output =
        bluepencil().current_dir(dir.path()).args(["--json", "report", "--no-cache", "a.md", "b.md"]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let count = |metrics: &serde_json::Value| -> Vec<u64> {
        let repeats = metrics["top_repeats"].as_array().unwrap();
        repeats
            .iter()
            .filter(|entry| entry[0].as_str().unwrap().contains("old red barn"))
            .map(|entry| entry[1].as_u64().unwrap())
            .collect()
    };
    assert_eq!(count(&result["files"][0]), [4]);
    assert_eq!(count(&result["files"][1]), [3]);
    assert_eq!(count(&result["total"]), [7]);
    let names: Vec<_> = result["files"].as_array().unwrap().iter().map(|file| &file["name"]).collect();
    assert_eq!(names, ["a.md", "b.md"]);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2, "report leaves no files behind");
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
    let output = bluepencil().current_dir(dir.path()).args(["--json", "report", "draft.md"]).output().unwrap();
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
