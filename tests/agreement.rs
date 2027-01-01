//! The CLI and the language server list what the library's review does, for one project.
//! `bluepencil-web` holds the browser and VS Code engine to the same fixture.
#[path = "common/mod.rs"]
mod common;

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use bluepencil::config::{Config, Project};
use bluepencil::{AnalysisEngine, CancellationToken, Format, review};
use serde_json::{Value, json};
use tower_lsp::lsp_types::Url;

/// The last section is adapted from *The Time Machine* (1895), long enough to have habits.
const TEXT: &str = include_str!("fixtures/agreement/chapter.md");

/// Dismisses the habit "dryly" at its last use, and a rule often enough to rank it out of sight.
const DISMISSALS: &str = include_str!("fixtures/agreement/dismissals.toml");

/// Rule, what it says, and the lines and columns where it starts and ends, counted in characters.
type Found = BTreeSet<(String, String, [usize; 4])>;

/// What a project shows by default, or every finding there is.
fn library(dir: &Path, text: &str, all: bool) -> Found {
    let project = Project::load(Project::locate(dir).as_deref(), dir).unwrap();
    let config = project.config.analysis();
    let mut engine =
        AnalysisEngine::new("chapter.md", text, Format::Markdown, config, project.lexicons.clone()).unwrap();
    while engine.pending() > 0 {
        engine.advance(usize::MAX, &CancellationToken::default());
    }
    let doc = engine.document();
    let dismissed = project.dismissals.within(doc);
    let least = if all { 0 } else { project.config.review.confidence };
    let found = review::findings(&engine, &dismissed, least, None).into_iter().map(|finding| {
        let (start, end) = (doc.position(finding.span.start), doc.position(finding.span.end));
        (finding.rule.to_owned(), finding.message.to_owned(), [start.line, start.column, end.line, end.column])
    });
    found.collect()
}

fn command_line(file: &Path, all: bool) -> Found {
    let output = common::bluepencil()
        .current_dir(file.parent().unwrap())
        .args(["review", "--json"])
        .args(all.then_some("--all"))
        .arg(file)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let output: Value = serde_json::from_slice(&output.stdout).unwrap();
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let at = |value: &Value| value.as_u64().unwrap() as usize;
    let found = output["findings"].as_array().unwrap().iter().map(|f| {
        let place = ["line", "column", "end_line", "end_column"].map(|key| at(&f[key]));
        (text(&f["rule"]), text(&f["message"]), place)
    });
    found.collect()
}

struct Server {
    process: Child,
    input: ChildStdin,
    messages: Receiver<Value>,
    sent: u64,
}

impl Server {
    fn start() -> Self {
        let mut process = Command::new(env!("CARGO_BIN_EXE_bluepencil-lsp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = process.stdin.take().unwrap();
        let mut output = BufReader::new(process.stdout.take().unwrap());
        let (sender, messages) = channel();
        std::thread::spawn(move || {
            loop {
                let mut length = 0;
                loop {
                    let mut header = String::new();
                    if output.read_line(&mut header).unwrap_or(0) == 0 {
                        return;
                    }
                    match header.trim().split_once(": ") {
                        Some(("Content-Length", value)) => length = value.parse().unwrap(),
                        Some(_) => {}
                        None => break,
                    }
                }
                let mut body = vec![0; length];
                output.read_exact(&mut body).unwrap();
                if sender.send(serde_json::from_slice(&body).unwrap()).is_err() {
                    return;
                }
            }
        });
        let mut server = Self { process, input, messages, sent: 0 };
        server.request("initialize", json!({ "capabilities": {} }));
        server.notify("initialized", json!({}));
        server
    }

    fn send(&mut self, message: &Value) {
        let body = message.to_string();
        write!(self.input, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.input.flush().unwrap();
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.sent += 1;
        self.send(&json!({ "jsonrpc": "2.0", "id": self.sent, "method": method, "params": params }));
        loop {
            let message = self.messages.recv_timeout(Duration::from_secs(30)).expect("the server stopped answering");
            if message["id"] == self.sent {
                return message;
            }
        }
    }

    fn dismissal(&mut self, uri: &Url, text: &str, rule: &str, passage: &str) -> Value {
        let (line, row) = text.lines().enumerate().find(|(_, row)| row.contains(passage)).unwrap();
        let range = json!({
            "start": { "line": line, "character": 0 },
            "end": { "line": line, "character": row.encode_utf16().count() }
        });
        let response = self.request(
            "textDocument/codeAction",
            json!({ "textDocument": { "uri": uri }, "range": range, "context": { "diagnostics": [] } }),
        );
        let command = response["result"]
            .as_array()
            .unwrap()
            .iter()
            .map(|action| &action["command"])
            .find(|command| {
                let arg = &command["arguments"][0];
                command["command"] == "bluepencil.dismiss" && arg["rule"] == rule && arg["passage"] == passage
            })
            .expect("missing dismissal action");
        assert!(command["arguments"][0]["publication"].as_str().is_some_and(|s| !s.is_empty()));
        json!({ "command": command["command"], "arguments": command["arguments"] })
    }

    /// Reads diagnostics for `text` until they are `expected`; partial results may come first.
    fn publishes(&self, text: &str, expected: &Found) {
        let mut last = Found::new();
        loop {
            let Ok(message) = self.messages.recv_timeout(Duration::from_secs(30)) else {
                assert_eq!(&last, expected);
                return;
            };
            if message["method"] == "textDocument/publishDiagnostics" {
                last =
                    message["params"]["diagnostics"].as_array().unwrap().iter().map(|d| diagnostic(text, d)).collect();
                if &last == expected {
                    return;
                }
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn diagnostic(text: &str, diagnostic: &Value) -> (String, String, [usize; 4]) {
    let rule = diagnostic["code"].as_str().unwrap();
    let (label, why) = bluepencil::rules::describe(rule).unwrap();
    let message = diagnostic["message"].as_str().unwrap();
    let message =
        message.strip_prefix(&format!("{label}: ")).and_then(|m| m.strip_suffix(&format!("\n{why}"))).unwrap();
    let place = |end: &str| {
        let position = &diagnostic["range"][end];
        let line = position["line"].as_u64().unwrap() as usize;
        let units = position["character"].as_u64().unwrap() as usize;
        let before: Vec<u16> = text.lines().nth(line).unwrap_or("").encode_utf16().take(units).collect();
        [line + 1, String::from_utf16(&before).unwrap().chars().count() + 1]
    };
    let ([line, column], [end_line, end_column]) = (place("start"), place("end"));
    (rule.to_owned(), message.to_owned(), [line, column, end_line, end_column])
}

#[test]
fn the_cli_and_the_language_server_agree_through_edits_and_dismissals() {
    let dir = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/agreement");
    std::fs::create_dir(dir.path().join("lists")).unwrap();
    for name in ["bluepencil.toml", "lists/tics.txt", "chapter.md"] {
        std::fs::copy(fixture.join(name), dir.path().join(name)).unwrap();
    }
    let file = dir.path().join("chapter.md");
    let uri = Url::from_file_path(&file).unwrap();

    let expected = library(dir.path(), TEXT, true);
    let rules: BTreeSet<_> = expected.iter().map(|(rule, ..)| rule.as_str()).collect();
    assert!(rules.len() >= 15, "the fixture should exercise most rules: {rules:?}");
    assert_eq!(command_line(&file, true), expected);

    let expected = library(dir.path(), TEXT, false);
    let rules: BTreeSet<_> = expected.iter().map(|(rule, ..)| rule.as_str()).collect();
    for rule in ["subject-verb-agreement", "cliche-fiction", "intensifier", "tic", "habit", "adverbial-tag"] {
        assert!(rules.contains(rule), "{rule} should be shown: {rules:?}");
    }
    assert!(!rules.contains("echo") && !rules.contains("passive"), "{rules:?}");
    assert_eq!(command_line(&file, false), expected);
    let mut server = Server::start();
    let opened = json!({ "uri": uri, "languageId": "markdown", "version": 1, "text": TEXT });
    server.notify("textDocument/didOpen", json!({ "textDocument": opened }));
    server.publishes(TEXT, &expected);

    let line = TEXT.lines().position(|line| line.starts_with('😀')).unwrap();
    let start = json!({ "line": line, "character": 3 });
    let inserted = "The keys to the cabinet is missing. ";
    let change = json!({ "range": { "start": start, "end": start }, "text": inserted });
    let edited = TEXT.replace("😀 ", &format!("😀 {inserted}"));
    server.notify(
        "textDocument/didChange",
        json!({ "textDocument": { "uri": uri, "version": 2 }, "contentChanges": [change] }),
    );
    std::fs::write(&file, &edited).unwrap();
    let shown = expected.len();
    let expected = library(dir.path(), &edited, false);
    assert_eq!(expected.len(), shown + 1);
    assert_eq!(command_line(&file, false), expected);
    server.publishes(&edited, &expected);

    let agreement = "The box of nails were heavy, and she walked slowly and quietly to the window.";
    let stale = server.dismissal(&uri, &edited, "subject-verb-agreement", agreement);

    // The language server reads the project again when its configuration changes.
    let config = dir.path().join("bluepencil.toml");
    let settings = std::fs::read_to_string(&config).unwrap();
    let reviewed = format!("[review]\nconfidence = 0\n\n{settings}");
    std::fs::write(&config, &reviewed).unwrap();
    let changed = json!({ "changes": [{ "uri": Url::from_file_path(&config).unwrap(), "type": 2 }] });
    server.notify("workspace/didChangeWatchedFiles", changed.clone());
    let expected = library(dir.path(), &edited, false);
    assert_eq!(expected, library(dir.path(), &edited, true));
    server.publishes(&edited, &expected);

    let current = server.dismissal(&uri, &edited, "subject-verb-agreement", agreement);
    assert_ne!(stale["arguments"][0]["publication"], current["arguments"][0]["publication"]);
    let passage = "The letter was taken by the keeper.";
    let dismissal = server.dismissal(&uri, &edited, "passive", passage);
    let mut wrong_passage = dismissal.clone();
    wrong_passage["arguments"][0]["passage"] = current["arguments"][0]["passage"].clone();
    let mut wrong_rule = dismissal.clone();
    wrong_rule["arguments"][0]["rule"] = current["arguments"][0]["rule"].clone();
    for invalid in [stale, wrong_passage, wrong_rule] {
        let response = server.request("workspace/executeCommand", invalid);
        assert_eq!(response["error"]["code"], -32602, "{response}");
        assert_eq!(std::fs::read_to_string(&config).unwrap(), reviewed);
    }

    let before = expected.len();
    let response = server.request("workspace/executeCommand", dismissal);
    assert_eq!(response.get("result"), Some(&Value::Null), "{response}");
    let mut dismissals = Config::parse(&reviewed).unwrap().dismiss;
    dismissals.push(bluepencil::dismiss::Dismissal { passage: passage.into(), rules: vec!["passive".into()] });
    assert_eq!(Config::parse(&std::fs::read_to_string(&config).unwrap()).unwrap().dismiss, dismissals);
    let expected = library(dir.path(), &edited, false);
    assert_eq!(expected.len(), before - 1);
    assert_eq!(command_line(&file, false), expected);
    server.publishes(&edited, &expected);

    std::fs::write(&config, format!("{settings}\n{DISMISSALS}")).unwrap();
    server.notify("workspace/didChangeWatchedFiles", changed);
    let expected = library(dir.path(), &edited, false);
    let habits: Vec<_> = expected.iter().filter(|(rule, ..)| rule == "habit").map(|(_, message, _)| message).collect();
    assert!(matches!(habits[..], [habit] if habit.starts_with("\"perhaps\"")), "{habits:?}");
    assert!(expected.iter().all(|(rule, ..)| rule != "adverbial-tag"));
    assert_eq!(command_line(&file, false), expected);
    server.publishes(&edited, &expected);
}
