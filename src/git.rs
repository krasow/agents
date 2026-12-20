// Uncommitted changes in a session's working directory.

use std::process::Command;

pub struct GitStatus {
    pub branch: Option<String>,
    /// `git status --short` lines, e.g. " M src/app.js".
    pub changed_files: Vec<String>,
    pub lines_added: u64,
    pub lines_removed: u64,
}

/// None if the directory isn't in a git repository.
pub fn status(dir: &str) -> Option<GitStatus> {
    if dir.is_empty() {
        return None;
    }
    let branch = git(dir, &["branch", "--show-current"])?;
    let short_status = git(dir, &["status", "--short"])?;
    let changed_files = short_status.lines().map(String::from).collect();

    // `--numstat` prints "added<TAB>removed<TAB>file" per file ("-" for binary files).
    let mut lines_added = 0;
    let mut lines_removed = 0;
    for line in git(dir, &["diff", "HEAD", "--numstat"]).unwrap_or_default().lines() {
        let mut columns = line.split('\t');
        lines_added += columns.next().and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
        lines_removed += columns.next().and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
    }

    Some(GitStatus {
        branch: Some(branch.trim().to_string()).filter(|b| !b.is_empty()),
        changed_files,
        lines_added,
        lines_removed,
    })
}

fn git(dir: &str, args: &[&str]) -> Option<String> {
    let output = Command::new("git").arg("-C").arg(dir).args(args).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}
