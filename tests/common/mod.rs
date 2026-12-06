#![allow(dead_code)]

use std::io::Read;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

pub fn unique_dir() -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    std::env::temp_dir().join(format!("bluepencil-test-{nanos}-{}-{n}", std::process::id()))
}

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
