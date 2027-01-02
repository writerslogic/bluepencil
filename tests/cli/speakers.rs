use crate::common::bluepencil;

fn speakers(config: &str) -> std::process::Output {
    speakers_for(config, "“Come in,” said Lizzy.\n\n“Thank you,” said Lizzy.\n")
}

fn speakers_for(config: &str, text: &str) -> std::process::Output {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::write(dir.join("one.md"), text).unwrap();
    std::fs::write(dir.join("bluepencil.toml"), config).unwrap();
    bluepencil()
        .current_dir(dir)
        .args(["--json", "speakers", "one.md"])
        .stdin(std::process::Stdio::null())
        .output()
        .expect("running bluepencil")
}

#[test]
fn resumed_speech_counts_one_turn_and_only_the_spoken_words() {
    let output = speakers_for("[[cast.characters]]\nname = \"Nora\"\n", "“Be quiet,” said Nora. “Stay close.”");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let rows: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["speaker"], "Nora");
    assert_eq!(rows[0]["coverage"], "complete");
    assert_eq!(rows[0]["lines"], 1);
    assert_eq!(rows[0]["words"], 4);
    assert_eq!(rows[0]["reported_lines"], 1);
    assert_eq!(rows[0]["guessed_lines"], 0);
}

#[test]
fn unresolved_speech_stays_unattributed_on_a_complete_read() {
    let output = speakers_for("", "“Hello.” The room was silent for a long while afterward.");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let rows: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["speaker"], "(unattributed)");
    assert_eq!(rows[0]["coverage"], "complete");
    assert_eq!(rows[0]["words"], 1);
    assert_eq!(rows[0]["guessed_words"], 0);
}

#[test]
fn cast_in_config_names_the_speaker_and_a_shared_alias_is_refused() {
    let named = speakers("[[cast.characters]]\nname = \"Elizabeth Bennet\"\naliases = [\"Lizzy\"]\n");
    assert!(named.status.success(), "stderr: {}", String::from_utf8_lossy(&named.stderr));
    let json: serde_json::Value = serde_json::from_slice(&named.stdout).unwrap();
    let total = |row: &serde_json::Value| row["lines"].as_u64().unwrap() + row["guessed_lines"].as_u64().unwrap();
    assert_eq!(json[0]["speaker"], "Elizabeth Bennet", "{json}");
    assert_eq!(total(&json[0]), 2, "{json}");

    let shared = speakers(
        "[[cast.characters]]\nname = \"Elizabeth Bennet\"\naliases = [\"Lizzy\"]\n\n\
         [[cast.characters]]\nname = \"Jane\"\naliases = [\"Lizzy\"]\n",
    );
    assert!(!shared.status.success());
    assert!(
        String::from_utf8_lossy(&shared.stderr).contains("names both"),
        "{}",
        String::from_utf8_lossy(&shared.stderr)
    );
}
