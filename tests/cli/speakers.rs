use crate::common::bluepencil;

fn speakers(config: &str) -> std::process::Output {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::write(dir.join("one.md"), "“Come in,” said Lizzy.\n\n“Thank you,” said Lizzy.\n").unwrap();
    std::fs::write(dir.join("bluepencil.toml"), config).unwrap();
    bluepencil()
        .current_dir(dir)
        .args(["--json", "speakers", "one.md"])
        .stdin(std::process::Stdio::null())
        .output()
        .expect("running bluepencil")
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
