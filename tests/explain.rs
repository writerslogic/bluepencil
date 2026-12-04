//! `--explain` against a local stand-in for the Claude API. No network, no key.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::mpsc;

/// Serves one HTTP request with a canned streamed Messages API reply whose text is
/// `reply_text`, and hands back the raw request (headers and body).
fn one_shot_server(reply_text: &str) -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = mpsc::channel();
    // Split the text across two deltas so the client has to concatenate.
    let mid = reply_text.len() / 2;
    let delta = |t: &str| {
        serde_json::json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": t}})
            .to_string()
    };
    let sse = format!(
        "event: message_start\ndata: {{\"type\":\"message_start\"}}\n\n\
         event: content_block_delta\ndata: {}\n\n\
         event: content_block_delta\ndata: {}\n\n\
         event: message_delta\ndata: {{\"type\":\"message_delta\",\"delta\":{{\"stop_reason\":\"end_turn\"}}}}\n\n\
         event: message_stop\ndata: {{\"type\":\"message_stop\"}}\n\n",
        delta(&reply_text[..mid]),
        delta(&reply_text[mid..]),
    );
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let body_start;
        loop {
            let n = stream.read(&mut chunk).unwrap();
            buf.extend_from_slice(&chunk[..n]);
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                body_start = i + 4;
                break;
            }
        }
        let head = String::from_utf8_lossy(&buf[..body_start]).to_string();
        let len: usize = head
            .lines()
            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap()))
            .unwrap();
        while buf.len() < body_start + len {
            let n = stream.read(&mut chunk).unwrap();
            buf.extend_from_slice(&chunk[..n]);
        }
        tx.send(head + &String::from_utf8_lossy(&buf[body_start..body_start + len])).unwrap();
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
            sse.len(),
            sse
        );
    });
    (format!("http://{addr}"), rx)
}

fn workspace(base_url: &str) -> tempdir::Dir {
    let dir = tempdir::Dir::new();
    std::fs::write(
        dir.path.join("bluepencil.toml"),
        format!("[model]\nbase_url = \"{base_url}\"\napi_key_env = \"BLUEPENCIL_TEST_KEY\"\nmax_findings = 1\n"),
    )
    .unwrap();
    std::fs::write(
        dir.path.join("ch.md"),
        "He was very tired. She was really quite done with it.\n\nHer grey eyes shone.\n\nMara's brown eyes caught the light.\n",
    )
    .unwrap();
    dir
}

fn bluepencil(dir: &std::path::Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_bluepencil"));
    cmd.current_dir(dir).stdin(std::process::Stdio::null());
    cmd
}

#[test]
fn explain_sends_findings_with_context_and_prints_the_note() {
    let reply = r#"{"notes": [{"index": 0, "verdict": "fix", "note": "Cut it: \"He was tired.\""}]}"#;
    let (url, rx) = one_shot_server(reply);
    let dir = workspace(&url);
    let out =
        bluepencil(&dir.path).args(["hedges", "ch.md", "--explain"]).env("BLUEPENCIL_TEST_KEY", "k").output().unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));

    let request = rx.recv().unwrap();
    assert!(request.contains("x-api-key: k"), "api key header missing:\n{request}");
    assert!(request.contains("anthropic-version: 2023-06-01"));
    let body: serde_json::Value = serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["output_config"]["format"]["type"], "json_schema");
    let user = body["messages"][0]["content"].as_str().unwrap();
    assert!(user.contains("Annotate these 1 findings"), "max_findings = 1 should cap the request:\n{user}");
    assert!(user.contains("\"rule\": \"hedge\""));
    assert!(user.contains("He was very tired."), "context sentence missing:\n{user}");

    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("→ fix: Cut it"), "note not printed:\n{stdout}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("explaining the first 1 of"), "cap not reported:\n{stderr}");
}

#[test]
fn explain_json_attaches_notes_to_findings() {
    let reply = r#"{"notes": [{"index": 0, "verdict": "keep", "note": "Idiomatic here."}]}"#;
    let (url, _rx) = one_shot_server(reply);
    let dir = workspace(&url);
    let out = bluepencil(&dir.path)
        .args(["hedges", "ch.md", "--explain", "--json"])
        .env("BLUEPENCIL_TEST_KEY", "k")
        .output()
        .unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let findings = json["findings"].as_array().unwrap();
    assert_eq!(findings[0]["note"]["verdict"], "keep");
    assert_eq!(findings[0]["note"]["note"], "Idiomatic here.");
    assert!(findings[1].get("note").is_none(), "unexplained findings carry no note key");
}

#[test]
fn explain_is_rejected_on_commands_that_do_not_support_it() {
    let dir = workspace("http://127.0.0.1:9");
    let out =
        bluepencil(&dir.path).args(["count", "ch.md", "--explain"]).env("BLUEPENCIL_TEST_KEY", "k").output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not supported"));
}

mod tempdir {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    pub struct Dir {
        pub path: PathBuf,
    }

    impl Dir {
        pub fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "bluepencil-explain-{}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}
