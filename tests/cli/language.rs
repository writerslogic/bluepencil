use crate::common::bluepencil;

#[test]
fn a_project_language_limits_commands_to_the_rules_that_read_it() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::write(dir.join("text.md"), "Anna öffnete die Tür und trat in das Haus. Das Haus war still.\n").unwrap();
    std::fs::write(dir.join("bluepencil.toml"), "[project]\nlanguage = \"de\"\n\n[check]\nmax_adverbs_per_1k = 1\n")
        .unwrap();
    let run = |args: &[&str]| {
        bluepencil()
            .current_dir(dir)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .expect("running bluepencil")
    };

    let adverbs = run(&["adverbs", "text.md"]);
    assert!(!adverbs.status.success());
    assert!(String::from_utf8_lossy(&adverbs.stderr).contains("cannot read prose in de"));

    let check = run(&["--json", "check", "text.md"]);
    assert!(check.status.success(), "stderr: {}", String::from_utf8_lossy(&check.stderr));
    let json: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(json["unassessed"], serde_json::json!(["adverbs"]), "{json}");
}
