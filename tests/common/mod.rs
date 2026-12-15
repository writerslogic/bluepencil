#![allow(dead_code)]

use std::io::Read;
use std::net::TcpStream;
use std::path::Path;
use std::process::Command;

pub fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .status()
        .expect("running git");
    assert!(status.success(), "git {args:?} failed in {}", dir.display());
}

/// Reads one HTTP request (headers and `content-length` body) and returns it as text.
/// Panics if the client closes early or stalls, so a broken test fails instead of hanging.
pub fn read_request(stream: &mut TcpStream) -> String {
    stream.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut fill = |bytes: &mut Vec<u8>| {
        let n = stream.read(&mut chunk).expect("reading request");
        assert!(n > 0, "client closed the connection before the request completed");
        bytes.extend_from_slice(&chunk[..n]);
    };
    let header_end = loop {
        fill(&mut bytes);
        if let Some(index) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            break index + 4;
        }
    };
    let len: usize = String::from_utf8_lossy(&bytes[..header_end])
        .lines()
        .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap()))
        .expect("request has no content-length");
    while bytes.len() < header_end + len {
        fill(&mut bytes);
    }
    String::from_utf8_lossy(&bytes[..header_end + len]).into_owned()
}

/// The `bluepencil` binary built for this test run.
pub fn bluepencil() -> Command {
    Command::new(env!("CARGO_BIN_EXE_bluepencil"))
}

/// A git repository in a temporary directory, removed when dropped.
pub struct Repo(tempfile::TempDir);

impl Repo {
    pub fn new() -> Self {
        let repo = Self(tempfile::tempdir().unwrap());
        git(repo.path(), &["init", "-q"]);
        git(repo.path(), &["config", "user.email", "test@example.com"]);
        git(repo.path(), &["config", "user.name", "Test"]);
        repo
    }

    pub fn path(&self) -> &Path {
        self.0.path()
    }

    pub fn write(&self, file: &str, text: &str) {
        let path = self.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Commits every change, including deletions and renames.
    pub fn commit(&self) {
        git(self.path(), &["add", "-A"]);
        git(self.path(), &["commit", "-q", "-m", "change"]);
    }
}

/// Runs `bluepencil --json ARGS` in `dir` and returns its exit status and parsed output.
pub fn json(dir: &Path, args: &[&str]) -> (bool, serde_json::Value) {
    let output = bluepencil()
        .current_dir(dir)
        .arg("--json")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .expect("running bluepencil");
    let value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|e| panic!("{e}; stderr: {}", String::from_utf8_lossy(&output.stderr)));
    (output.status.success(), value)
}
