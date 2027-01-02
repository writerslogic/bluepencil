use crate::common::{Repo, bluepencil, json};

#[cfg(target_os = "linux")]
#[test]
fn stdout_failures_are_cli_errors_and_closed_pipes_keep_the_check_result() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("draft.md"), "The rain fell.").unwrap();
    std::fs::write(dir.path().join("bluepencil.toml"), "[check]\nmax_sentence_words = 1\n").unwrap();
    for command in ["count", "report", "check"] {
        for json in [false, true] {
            let mut cmd = bluepencil();
            if json {
                cmd.arg("--json");
            }
            cmd.current_dir(dir.path()).args([command, "draft.md"]);
            let full = std::fs::OpenOptions::new().write(true).open("/dev/full").unwrap();
            let output = cmd.stdout(full).output().unwrap();
            let err = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(2), "{command} json={json}: {err}");
            assert!(err.starts_with("bluepencil: writing stdout"), "{command} json={json}: {err}");

            let (reader, writer) = std::io::pipe().unwrap();
            drop(reader);
            let output = cmd.stdout(writer).output().unwrap();
            assert_eq!(output.status.code(), Some(i32::from(command == "check")), "{command} json={json}");
            assert!(output.stderr.is_empty(), "{command} json={json}: {}", String::from_utf8_lossy(&output.stderr));
        }
    }
}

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
fn each_check_limit_matches_the_corresponding_report_metric() {
    let dir = tempfile::tempdir().unwrap();
    let draft = "She filled the kettle. She lifted the kettle. She washed the kettle. She dropped the kettle. \
                 At the end of the day, she noticed an extraordinary collection of mysterious photographs. \
                 She walked slowly along the corridor in the direction of the laboratory.\n\n\
                 “The investigation requires considerable patience and careful observation,” Elizabeth said.";
    std::fs::write(dir.path().join("draft.md"), draft).unwrap();
    let (ok, report) = json(dir.path(), &["report", "draft.md"]);
    assert!(ok, "{report}");
    let value = |path: &str| report["total"].pointer(path).unwrap().as_f64().unwrap();
    let rate = |path: &str| value(path) * 1000.0 / value("/counts/words");
    for (limit, rule, expected) in [
        ("max_echoes_per_1k = 0.0", "echoes per 1k words", rate("/echoes")),
        ("max_adverbs_per_1k = 0.0", "adverbs per 1k words", rate("/adverbs")),
        ("max_filter_per_1k = 0.0", "filter words per 1k words", rate("/filter")),
        ("max_cliches = 0", "cliches", value("/cliches")),
        ("max_repeated_starter_runs = 0", "repeated opener runs", value("/repeated_starter_runs")),
        ("max_monotonous_runs = 0", "monotonous runs", value("/monotonous_runs")),
        ("max_sentence_words = 1", "longest sentence (words)", value("/sentence_lengths/max")),
        ("max_grade = 0.0", "Flesch-Kincaid grade", value("/readability/flesch_kincaid_grade")),
        ("min_mattr = 1.0", "MATTR", value("/diversity/mattr")),
        ("max_dialogue_ratio = 0.0", "dialogue ratio", value("/dialogue/ratio")),
    ] {
        std::fs::write(dir.path().join("bluepencil.toml"), format!("[check]\n{limit}\n")).unwrap();
        let (ok, check) = json(dir.path(), &["check", "draft.md"]);
        assert!(!ok && check["passed"] == false && check.get("unassessed").is_none(), "{limit} {check}");
        let rows = check["violations"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{limit} {check}");
        assert_eq!(rows[0]["rule"], rule);
        assert!((rows[0]["actual"].as_f64().unwrap() - expected).abs() < 1e-10, "{limit} {check}");
    }
}

#[test]
fn overuse_alone_excludes_names_and_warns_in_input_order() {
    let dir = tempfile::tempdir().unwrap();
    let names = "That morning Elizabeth met Thomas. At noon Elizabeth greeted Jane. By dusk Elizabeth left.";
    let kettle = "The kettle rattled. She lifted the kettle. Steam rose from the kettle.";
    let lantern = "He lit the lantern. A lantern hung outside. The lantern faded.";
    std::fs::write(dir.path().join("z.md"), format!("{names} {kettle}")).unwrap();
    std::fs::write(dir.path().join("names.md"), names).unwrap();
    std::fs::write(dir.path().join("a.md"), format!("{names} {kettle} {lantern}")).unwrap();
    let settings = "[check]\nmax_overused = 0\n[check.severity]\noverused = \"warn\"\n";
    std::fs::write(dir.path().join("bluepencil.toml"), settings).unwrap();
    let run = |command: &str| json(dir.path(), &[command, "z.md", "names.md", "a.md"]);
    let (ok, report) = run("report");
    assert!(ok, "{report}");
    let counts: Vec<_> = report["files"].as_array().unwrap().iter().map(|f| f["overused"].as_u64().unwrap()).collect();
    assert_eq!(counts, [1, 0, 2]);
    let (ok, check) = run("check");
    assert!(ok, "{check}");
    assert_eq!(
        check,
        serde_json::json!({"passed": true, "violations": [
            {"file": "z.md", "rule": "overused words", "limit": 0.0, "actual": 1.0, "severity": "warn"},
            {"file": "a.md", "rule": "overused words", "limit": 0.0, "actual": 2.0, "severity": "warn"}
        ]})
    );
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
