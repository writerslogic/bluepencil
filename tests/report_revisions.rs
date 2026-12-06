use std::process::Command;

#[test]
fn report_points_to_revisable_passages_and_escapes_html() {
    let dir = tempfile::tempdir().unwrap();
    let name = "draft&notes.md";
    std::fs::write(dir.path().join(name), "The gravel was cold. The gravel was wet.\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_bluepencil"))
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
    let output = Command::new(env!("CARGO_BIN_EXE_bluepencil"))
        .current_dir(dir.path())
        .args(["--json", "report", "draft.md"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let revisions = result["revisions"].as_array().unwrap();
    assert!(revisions.iter().filter(|item| item["rule"] == "echo").count() <= 3);
    assert!(revisions.iter().any(|item| item["rule"] != "echo"));
}

#[test]
fn report_shortlists_narrated_perception_while_counting_all_filter_matches() {
    let dir = tempfile::tempdir().unwrap();
    let draft = "The foyer smelled of smoke. The syrup tasted like honey. “I think I know,” she said.\n\n\
                 She noticed the jammed lock.";
    std::fs::write(dir.path().join("draft.md"), draft).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_bluepencil"))
        .current_dir(dir.path())
        .args(["--json", "report", "draft.md", "--no-cache"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["total"]["filter"], 5);
    let filters: Vec<_> =
        result["revisions"].as_array().unwrap().iter().filter(|item| item["rule"] == "filter").collect();
    assert_eq!(filters.len(), 1);
    assert_eq!(filters[0]["message"], "noticed");
    assert_eq!(filters[0]["line"], 3);
    assert_eq!(filters[0]["column"], 5);
}
