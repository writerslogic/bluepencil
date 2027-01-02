use std::path::Path;

use serde_json::Value;

use crate::common::{Repo, bluepencil};

fn json(dir: &Path, args: &[&str]) -> Value {
    let result = bluepencil().current_dir(dir).arg("--json").args(args).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
fn report_scores_merged_denominators_across_unequal_sentence_lengths() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let a = "Birds sing. Cats nap.";
    let b = "The red fox ran up the hill and out of sight.";
    std::fs::write(dir.join("a.txt"), a).unwrap();
    std::fs::write(dir.join("b.txt"), b).unwrap();
    std::fs::write(dir.join("joined.txt"), format!("{a}\n\n{b}")).unwrap();
    let joined = json(dir, &["readability", "joined.txt"]);
    let report = json(dir, &["report", "a.txt", "b.txt"]);
    let total = &report["total"];
    assert_eq!(total["readability_method"], "blue_pencil");
    assert_eq!(total["readability_availability"], "complete");
    assert_eq!(total["readability_totals"]["sentences"], 3);
    assert_eq!(total["readability_totals"], joined[0]["totals"]);
    assert_eq!(total["readability"], joined[0]["document"]);
}

#[test]
fn smog_requires_thirty_eligible_sentences_and_returns_source_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let sentence = "Élodie took the boat.";
    for count in [29, 30, 31] {
        let text = format!("{sentence} ").repeat(count) + "Unfinished";
        std::fs::write(dir.join("sample.txt"), &text).unwrap();
        let output = json(dir, &["readability", "sample.txt"]);
        assert_eq!(output[0]["method"], "blue_pencil");
        assert_eq!(output[0]["availability"], "complete");
        let smog = &output[0]["smog"];
        assert_eq!(smog["eligible_sentence_count"], count);
        let samples = smog["sampled_sentences"].as_array().unwrap();
        if count < 30 {
            assert_eq!(smog["availability"], "insufficient_sample");
            assert!(smog["grade"].is_null() && samples.is_empty());
        } else {
            assert_eq!(smog["availability"], "complete");
            assert!(smog["grade"].is_number());
            assert_eq!(samples.len(), 30);
            for sample in samples {
                let start = sample["start"].as_u64().unwrap() as usize;
                let end = sample["end"].as_u64().unwrap() as usize;
                assert_eq!(&text[start..end], sentence);
            }
        }
    }
}

#[test]
fn unavailable_grades_are_not_checked_or_printed_as_real_scores() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for (language, text, status, note) in [
        ("en", "123. 😀", "insufficient_sample", "insufficient sample"),
        ("de", "Der Wald ist still.", "unsupported_language", "not assessed in this language"),
    ] {
        let config = format!("[project]\nlanguage = \"{language}\"\n[check]\nmax_grade = 0.0\n");
        std::fs::write(dir.join("bluepencil.toml"), config).unwrap();
        std::fs::write(dir.join("sample.txt"), text).unwrap();
        let output = json(dir, &["readability", "sample.txt"]);
        assert_eq!(output[0]["availability"], status);
        assert_eq!(output[0]["smog"]["availability"], status);
        let report = json(dir, &["report", "sample.txt", "--html", "report.html"]);
        assert_eq!(report["total"]["readability_availability"], status);
        assert!(std::fs::read_to_string(dir.join("report.html")).unwrap().contains(note));
        let check = json(dir, &["check", "sample.txt"]);
        assert_eq!(check["unassessed"], serde_json::json!(["grade"]));
        assert_eq!(check["insufficient_grade_samples"].is_array(), language == "en");
    }
    let result = bluepencil().current_dir(dir).args(["readability", "sample.txt"]).output().unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("cannot read prose in de"));
}

#[test]
fn chinese_echoes_are_opt_in_and_use_the_same_units_in_the_report() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let config = "[project]\nlanguage = \"zh\"\n";
    std::fs::write(dir.join("bluepencil.toml"), config).unwrap();
    std::fs::write(dir.join("sample.txt"), "风吹过山谷，雪落在山谷。").unwrap();
    let disabled = bluepencil().current_dir(dir).args(["--json", "echoes", "sample.txt"]).output().unwrap();
    assert!(!disabled.status.success());
    std::fs::write(dir.join("bluepencil.toml"), format!("{config}[echoes]\ncharacter_echoes = true\n")).unwrap();
    let output = json(dir, &["echoes", "sample.txt"]);
    assert_eq!(output[0]["distance_unit"], "characters");
    assert_eq!(output[0]["echoes"][0]["word"], "山谷");
    assert_eq!(output[0]["echoes"][0]["distance"], 5);
    let report = json(dir, &["report", "sample.txt"]);
    assert_eq!(report["total"]["echoes"], 1);
    assert!(report["revisions"][0]["message"].as_str().unwrap().ends_with("5 characters later"));
}

#[test]
fn missing_speech_only_withholds_measurements_that_need_it() {
    let repo = Repo::new();
    let dir = repo.path();
    let config = "[project]\nlanguage = \"nl\"\n";
    repo.write("bluepencil.toml", config);
    repo.write("prose.txt", "De lantaarn stond daar.");
    repo.write("script.fountain", "INT. ROOM - DAY\n\nMARA\nIk zie het licht.\n\nZe sluit de deur.");
    repo.commit();
    repo.write("prose.txt", "De lantaarn stond dicht bij de lantaarn.");
    repo.commit();

    let dialogue = json(dir, &["dialogue", "prose.txt", "script.fountain"]);
    assert_eq!(dialogue[0]["evidence"]["speech"], "unsupported");
    assert!(dialogue[0]["dialogue"].is_null());
    assert_eq!(dialogue[1]["dialogue"]["dialogue_words"], 4);
    assert!(dialogue[1].get("evidence").is_none());
    let lexical = json(dir, &["echoes", "prose.txt"]);
    assert_eq!(lexical[0]["echoes"][0]["word"], "lantaarn");

    let exclusions = "[echoes]\ninclude_dialogue = false\n[check]\nmax_echoes_per_1k = 0.0\nmin_dialogue_ratio = 0.1\n";
    repo.write("bluepencil.toml", &format!("{config}{exclusions}"));
    let echoes = json(dir, &["echoes", "prose.txt"]);
    assert_eq!(echoes[0]["evidence"]["speech"], "unsupported");
    assert!(echoes[0]["echoes"].is_null());
    let check = json(dir, &["check", "prose.txt"]);
    assert_eq!(check["unassessed"], serde_json::json!(["echoes", "dialogue_ratio"]));
    let scoped = json(dir, &["check", "--since", "HEAD~1", "prose.txt"]);
    assert_eq!(scoped["unassessed"], serde_json::json!(["echoes"]));
    let report =
        json(dir, &["report", "prose.txt", "script.fountain", "--html", "report.html", "--trend-since", "HEAD~1"]);
    let unavailable = report["total"]["unassessed"].as_array().unwrap();
    for metric in ["echoes", "dialogue"] {
        assert!(unavailable.iter().any(|name| name == metric));
        assert!(!report["files"][1]["unassessed"].as_array().unwrap().iter().any(|name| name == metric));
    }
    assert_eq!(report["files"][1]["dialogue"]["dialogue_words"], 4);
    let html = std::fs::read_to_string(dir.join("report.html")).unwrap();
    assert!(html.contains("n/a</span><span class=\"label\">dialogue"));
    assert!(html.contains("Word count over time"));
    assert!(!html.contains("Style flags per 1,000 words over time"));
}

#[test]
fn unavailable_names_are_distinct_from_a_manuscript_without_characters() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::write(dir.join("bluepencil.toml"), "[project]\nlanguage = \"nl\"\n").unwrap();
    std::fs::write(dir.join("scene.fountain"), "INT. ROOM - DAY\n\nMARA\nIk kom.").unwrap();
    for command in ["cast", "continuity"] {
        let result = bluepencil().current_dir(dir).args(["--json", command, "scene.fountain"]).output().unwrap();
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
        assert!(String::from_utf8_lossy(&result.stderr).contains("name coverage is unsupported"));
    }
}

#[test]
fn an_unread_section_retains_the_independent_pacing_measures() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let text = "é".repeat(bluepencil::narrative_graph::error::TEXT_LIMIT / 2 + 1);
    std::fs::write(dir.join("long.txt"), text).unwrap();
    let output = json(dir, &["arc", "long.txt"]);
    assert_eq!(output[0]["evidence"]["speech"], "partial");
    assert_eq!(output[0]["unassessed"], serde_json::json!(["dialogue_ratio"]));
    assert_eq!(output[0]["sections"][0]["words"], 1);
}
