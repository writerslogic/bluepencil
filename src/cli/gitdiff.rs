use std::ops::RangeInclusive;
use std::path::Path;
use std::process::Command;

use anyhow::{Context as _, Result, bail};
use bluepencil::{Document, Format};

/// Line ranges (1-based, inclusive) added or modified in `name` since `since`, read from
/// `git diff --unified=0`'s hunk headers. A hunk with zero added lines (a pure deletion)
/// contributes nothing, since there's nothing left in the current file to check.
pub fn changed_lines(since: &str, name: &str) -> Result<Vec<RangeInclusive<usize>>> {
    reject_option(since)?;
    let git_path = repo_relative_path(name)?;
    // `:/` anchors the pathspec at the repo root; git resolves pathspecs from the working directory.
    let output = Command::new("git")
        .args(["diff", "--unified=0", "--no-color", since, "--", &format!(":/{git_path}")])
        .output()?;
    if !output.status.success() {
        bail!("git diff failed: {}", String::from_utf8_lossy(&output.stderr));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(text.lines().filter_map(parse_hunk_header).collect())
}

/// Turns a document name (relative to the current directory, or absolute when
/// `project.files` was expanded against the config's directory) into a path relative to the
/// repo root, in git's `/` style.
///
/// Git itself resolves the name's parent directory: `std::env::current_dir` and `strip_prefix`
/// can disagree with `git rev-parse` on Windows (verbatim prefixes, short names) and do not
/// normalize `..`. The result suits `git show`; `git diff` pathspecs are relative to the
/// working directory, so callers must anchor it with `:/` (see `changed_lines`).
pub fn repo_relative_path(name: &str) -> Result<String> {
    if name == "<stdin>" {
        bail!("comparing against git history needs a real file, not stdin");
    }
    let path = Path::new(name);
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let file_name =
        path.file_name().with_context(|| format!("{name} has no file name"))?.to_string_lossy().replace('\\', "/");
    let parent_prefix = git_output_in(parent, &["rev-parse", "--show-prefix"])
        .with_context(|| format!("{name} is outside the git repository"))?;
    Ok(format!("{}{file_name}", parent_prefix.trim()))
}

fn git_output_in(dir: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git").arg("-C").arg(dir).args(args).output().context("running git")?;
    if !output.status.success() {
        bail!("git -C {} {}: {}", dir.display(), args.join(" "), String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn git_output(args: &[&str]) -> Result<String> {
    let output = Command::new("git").args(args).output().context("running git")?;
    if !output.status.success() {
        bail!("git {}: {}", args.join(" "), String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Resolves a commit, tag, branch, or `YYYY-MM-DD` date to the sha of the commit it names
/// (for a date, the most recent commit at or before it).
pub fn resolve_ref(spec: &str) -> Result<String> {
    reject_option(spec)?;
    if let Ok(sha) = git_output(&["rev-parse", "--verify", &format!("{spec}^{{commit}}")]) {
        return Ok(sha.trim().to_string());
    }
    // `git rev-list --before` ignores an unparseable date, so validate the ref first.
    if !looks_like_date(spec) {
        bail!("`{spec}` is not a git ref bluepencil can resolve (dates must look like YYYY-MM-DD)");
    }
    let sha = git_output(&["rev-list", "-1", "--before", spec, "HEAD"])?;
    let sha = sha.trim();
    if sha.is_empty() {
        bail!("no commit before `{spec}`");
    }
    Ok(sha.to_string())
}

/// A revision starting with `-` would be parsed by git as an option, such as `--output=<file>`.
fn reject_option(spec: &str) -> Result<()> {
    if spec.starts_with('-') {
        bail!("`{spec}` is not a git revision");
    }
    Ok(())
}

fn looks_like_date(spec: &str) -> bool {
    let date = spec.split(['T', ' ']).next().unwrap_or(spec);
    let mut parts = date.split('-');
    let digits = |s: &str, len: usize| s.len() == len && s.chars().all(|c| c.is_ascii_digit());
    matches!(
        (parts.next(), parts.next(), parts.next(), parts.next()),
        (Some(y), Some(m), Some(d), None) if digits(y, 4) && digits(m, 2) && digits(d, 2)
    )
}

/// The file's text at `rev`, or `None` when it genuinely doesn't exist there; any other git
/// failure is propagated rather than silently folded into "doesn't exist".
pub fn git_show(rev: &str, git_path: &str) -> Result<Option<String>> {
    reject_option(rev)?;
    let spec = format!("{rev}:{git_path}");
    let output = Command::new("git").env("LC_ALL", "C").args(["show", &spec]).output().context("running git show")?;
    if output.status.success() {
        return Ok(Some(String::from_utf8_lossy(&output.stdout).into_owned()));
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    if stderr.contains("does not exist in") || stderr.contains("exists on disk, but not in") {
        return Ok(None);
    }
    bail!("git show {spec}: {}", stderr.trim());
}

/// The name `current_path` had at `rev`, if git's own rename detection pairs it with a
/// differently-named file by `later_rev`. `git diff`'s pathspec restricts rename detection to
/// the intersection of what's present on both sides, so this deliberately runs unrestricted
/// and filters the output instead of passing `current_path` as a pathspec.
pub fn renamed_from(rev: &str, later_rev: &str, current_path: &str) -> Result<Option<String>> {
    let output = Command::new("git")
        .args(["diff", "-M", "--name-status", rev, later_rev])
        .output()
        .context("running git diff")?;
    if !output.status.success() {
        bail!("git diff -M --name-status {rev} {later_rev}: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let mut parts = line.split('\t');
        let Some(status) = parts.next() else { continue };
        if !status.starts_with('R') {
            continue;
        }
        if let (Some(from), Some(to)) = (parts.next(), parts.next())
            && to == current_path
        {
            return Ok(Some(from.to_string()));
        }
    }
    Ok(None)
}

/// The text of `current_path` as of `rev`, following a rename to `later_rev`'s name if git
/// pairs one, or `None` if the path genuinely doesn't exist at `rev` under any name git can
/// trace. Returns the path the content was actually found under, since a rename can also
/// change the file's extension and so its `Format`.
fn resolve_at(rev: &str, later_rev: &str, current_path: &str) -> Result<Option<(String, String)>> {
    if let Some(text) = git_show(rev, current_path)? {
        return Ok(Some((current_path.to_string(), text)));
    }
    if let Some(old_path) = renamed_from(rev, later_rev, current_path)?
        && let Some(text) = git_show(rev, &old_path)?
    {
        return Ok(Some((old_path, text)));
    }
    Ok(None)
}

/// Word count of `current_path` as of `rev`, following a rename to `later_rev`'s name if git
/// pairs one, rather than reporting 0 for a file that only looks new under its current name.
pub fn word_count_at(rev: &str, later_rev: &str, current_path: &str) -> Result<usize> {
    Ok(resolve_at(rev, later_rev, current_path)?.map(|(path, text)| count_words(&path, text)).unwrap_or(0))
}

/// `current_path` parsed as of `rev`, following a rename the same way `word_count_at` does.
/// `None` when the file doesn't exist at `rev` under any traceable name, so a caller sampling
/// across several commits can skip that file at that point rather than treating it as empty.
pub fn document_at(
    rev: &str,
    later_rev: &str,
    current_path: &str,
    parse: impl FnOnce(String, String, Format) -> Document,
) -> Result<Option<Document>> {
    Ok(resolve_at(rev, later_rev, current_path)?.map(|(path, text)| {
        let format = Format::from_path(Path::new(&path));
        parse(current_path.to_string(), text, format)
    }))
}

fn count_words(git_path: &str, text: String) -> usize {
    let format = Format::from_path(Path::new(git_path));
    Document::mechanical(git_path.to_string(), text, format).word_count()
}

/// Parses `@@ -a,b +c,d @@ ...` for the `+c,d` side. `d` defaults to 1 when omitted
/// (a single-line hunk); a hunk with `d == 0` is a pure deletion, so it's skipped.
fn parse_hunk_header(line: &str) -> Option<RangeInclusive<usize>> {
    let rest = line.strip_prefix("@@ ")?;
    let plus = rest.split(' ').find(|p| p.starts_with('+'))?;
    let (start, count) = match plus[1..].split_once(',') {
        Some((s, c)) => (s.parse().ok()?, c.parse().ok()?),
        None => (plus[1..].parse().ok()?, 1),
    };
    if count == 0 { None } else { Some(start..=(start + count - 1)) }
}

#[cfg(test)]
mod tests {
    use super::{looks_like_date, parse_hunk_header, reject_option};

    #[test]
    fn hunk_headers() {
        let cases = [
            ("@@ -10,2 +10,5 @@ fn foo() {", Some(10..=14)),
            ("@@ -3 +3 @@", Some(3..=3)),
            ("@@ -5,3 +5,0 @@", None),
            ("@@ -1,0 +1,1 @@", Some(1..=1)),
            ("@@ -1 +x,2 @@", None),
            ("@@ -1 @@", None),
            ("diff --git a/x b/x", None),
            ("", None),
        ];
        for (line, expected) in cases {
            assert_eq!(parse_hunk_header(line), expected, "{line:?}");
        }
    }

    #[test]
    fn only_iso_dates_are_dates() {
        for date in ["2026-09-01", "2026-09-01T12:00:00", "2026-09-01 12:00"] {
            assert!(looks_like_date(date), "{date}");
        }
        for other in ["HEAD~5", "not-a-real-ref", "release-2026-09", "2026-9-1", "2026-09-01-02", ""] {
            assert!(!looks_like_date(other), "{other}");
        }
    }

    #[test]
    fn revisions_that_look_like_options_are_rejected() {
        assert!(reject_option("--output=/tmp/x").is_err());
        assert!(reject_option("-1").is_err());
        assert!(reject_option("HEAD~1").is_ok());
    }
}
