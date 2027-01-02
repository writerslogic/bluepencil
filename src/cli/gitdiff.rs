use std::collections::{BTreeMap, btree_map::Entry};
use std::io::{BufRead, BufReader};
use std::ops::RangeInclusive;
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context as _, Result, bail, ensure};
use bluepencil::{Document, Format};

type FileSlots = BTreeMap<PathBuf, Vec<usize>>;

/// One set of current-side, one-based inclusive ranges per input, in input order.
pub fn changed_lines(since: &str, paths: &[PathBuf]) -> Result<Vec<Vec<RangeInclusive<usize>>>> {
    reject_option(since)?;
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let root = git_output(&["rev-parse", "--show-toplevel"])?;
    let root = Path::new(root.trim_end_matches(['\r', '\n'])).canonicalize()?;
    let mut directories = BTreeMap::new();
    let mut files = FileSlots::new();
    for (slot, path) in paths.iter().enumerate() {
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        if let Entry::Vacant(entry) = directories.entry(parent) {
            let absolute = parent.canonicalize().with_context(|| format!("resolving {}", parent.display()))?;
            let relative = absolute
                .strip_prefix(&root)
                .with_context(|| format!("{} is outside the git repository", path.display()))?;
            entry.insert(relative.to_owned());
        }
        let name = path.file_name().with_context(|| format!("{} has no file name", path.display()))?;
        let relative = directories[parent].join(name);
        #[cfg(windows)]
        let relative = PathBuf::from(relative.to_string_lossy().replace('\\', "/"));
        files.entry(relative).or_default().push(slot);
    }

    let mut child = Command::new("git")
        .current_dir(&root)
        .args(["--literal-pathspecs", "diff", "--patch-with-raw", "-z", "--unified=0", "--inter-hunk-context=0"])
        .args(["--no-relative", "--no-renames", "--no-color", "--no-ext-diff", "--no-textconv", "--submodule=short"])
        .args([since, "--"])
        .args(pathspecs(&files))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .context("running git diff")?;
    let mut ranges = vec![Vec::new(); paths.len()];
    let output = child.stdout.take().expect("git diff stdout is piped");
    let parsed = read_patch(BufReader::new(output), &files, &mut ranges);
    let status = child.wait().context("waiting for git diff")?;
    parsed?;
    ensure!(status.success(), "git diff failed: {status}");
    Ok(ranges)
}

/// Keep the command line below the Windows limit. Widen to parent directories only
/// as needed. The raw path lookup still restricts results to the requested files.
fn pathspecs(files: &FileSlots) -> Vec<&Path> {
    let mut paths: Vec<_> = files.keys().map(PathBuf::as_path).collect();
    while paths.iter().map(|path| path.as_os_str().len() + 3).sum::<usize>() > 24 * 1024 {
        let mut widened = false;
        for path in &mut paths {
            if let Some(parent) = (*path).parent().filter(|p| !p.as_os_str().is_empty()) {
                *path = parent;
                widened = true;
            }
        }
        if !widened {
            return vec![Path::new(".")];
        }
        paths.sort_unstable();
        paths.dedup();
    }
    paths
}

fn read_patch(mut input: impl BufRead, files: &FileSlots, ranges: &mut [Vec<RangeInclusive<usize>>]) -> Result<()> {
    // --patch-with-raw -z emits an ordered list of unquoted names before the patch.
    // With renames disabled every record has one name, even when it contains a newline.
    let mut patches = Vec::new();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        if input.read_until(0, &mut buf)? == 0 && patches.is_empty() {
            return Ok(());
        }
        ensure!(buf.pop() == Some(0), "incomplete git diff metadata");
        if buf.is_empty() {
            break;
        }
        ensure!(buf.starts_with(b":"), "invalid git diff metadata");
        let type_changed = buf.ends_with(b" T");
        buf.clear();
        input.read_until(0, &mut buf)?;
        ensure!(buf.pop() == Some(0) && !buf.is_empty(), "missing git diff path");
        #[cfg(unix)]
        let name = Path::new(std::ffi::OsStr::from_bytes(&buf));
        #[cfg(not(unix))]
        let name = Path::new(std::str::from_utf8(&buf)?);
        let slots = files.get(name);
        if type_changed {
            patches.push(None); // Git prints a deletion before the new file.
        }
        patches.push(slots);
    }

    let mut patches = patches.into_iter();
    let mut current = None;
    loop {
        buf.clear();
        if input.read_until(b'\n', &mut buf)? == 0 {
            break;
        }
        if buf.starts_with(b"diff --git ") {
            current = patches.next().context("unexpected git diff patch")?;
        } else if let Some(slots) = current
            && buf.starts_with(b"@@ ")
            && let Some(range) = parse_hunk_header(&String::from_utf8_lossy(&buf))
        {
            for &slot in slots {
                ranges[slot].push(range.clone());
            }
        }
    }
    ensure!(patches.len() == 0, "missing git diff patch");
    Ok(())
}

/// Turns a document name (relative to the current directory, or absolute when
/// `project.files` was expanded against the config's directory) into a path relative to the
/// repo root, in git's `/` style.
///
/// Git itself resolves the name's parent directory: `std::env::current_dir` and `strip_prefix`
/// can disagree with `git rev-parse` on Windows (verbatim prefixes, short names) and do not
/// normalize `..`. The result suits `git show`.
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
    use super::{FileSlots, looks_like_date, parse_hunk_header, pathspecs, read_patch, reject_option};
    use std::path::{Path, PathBuf};

    #[test]
    fn raw_names_keep_patches_aligned_across_binary_mode_and_type_changes() {
        let diff = concat!(
            ":100644 100644 abc def M\0a.bin\0",
            ":100644 100755 abc abc M\0b.md\0",
            ":120000 100644 abc def T\0c.md\0",
            ":100644 100644 abc def M\0other.md\0",
            ":100644 100644 abc def M\0海 [one].md\0\0",
            "diff --git a/a.bin b/a.bin\nBinary files a/a.bin and b/a.bin differ\n",
            "diff --git a/b.md b/b.md\nold mode 100644\nnew mode 100755\n",
            "diff --git a/c.md b/c.md\ndeleted file mode 120000\n@@ -1 +0,0 @@\n-old\n",
            "diff --git a/c.md b/c.md\nnew file mode 100644\n@@ -0,0 +1 @@\n+new\n",
            "diff --git a/other.md b/other.md\n@@ -8 +9 @@\n-old\n+new\n",
            "diff --git \"a/\\346\\265\\267 [one].md\" \"b/\\346\\265\\267 [one].md\"\n",
            "@@ -1 +1,2 @@\n-old\n+diff --git a/fake b/fake\n+@@ -9 +9 @@\n@@ -5 +6 @@\n-old\n+new\n",
        );
        let files = FileSlots::from([
            (PathBuf::from("海 [one].md"), vec![0, 4]),
            (PathBuf::from("b.md"), vec![1]),
            (PathBuf::from("c.md"), vec![2]),
            (PathBuf::from("a.bin"), vec![3]),
        ]);
        let mut ranges = vec![Vec::new(); 5];
        read_patch(diff.as_bytes(), &files, &mut ranges).unwrap();
        let added = std::iter::once(1..=1).collect::<Vec<_>>();
        assert_eq!(ranges, [vec![1..=2, 6..=6], vec![], added, vec![], vec![1..=2, 6..=6]]);
    }

    #[test]
    fn many_chapters_share_a_directory_pathspec() {
        let files = (0..2000).map(|n| (PathBuf::from(format!("chapters/part {n}.md")), vec![n])).collect();
        assert_eq!(pathspecs(&files), [Path::new("chapters")]);
    }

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
