# agents

A terminal board of your Claude Code sessions: which ones are waiting for you, which are working, and what each one changed.

> **Disclaimer:** made with AI as a personal tool. It reads files Claude Code writes under `~/.claude`, whose format isn't a public API and may change. Nothing leaves your machine.

```sh
cargo install --path .
agents
```

## Usage

```
agents: a board of your Claude Code sessions

Usage: agents [options]

Options:
  -l, --list       Print the sessions once and exit (tab-separated: state, active, repo, title)
  -d, --days N     Only show ended sessions from the last N days (default: all)
      --no-bell    Don't ring the bell when a session starts waiting for you
  -V, --version    Show the version
  -h, --help       Show this help

Keys:
  up/down, j/k     Move
  g / G            First / last session
  enter            Go to a running session's tmux pane, or resume an ended session
  d                Show the session directory's git diff in a pager
  s                Open a shell in the session's directory
  x                Delete an ended session's transcript (asks first; it can't be resumed after)
  e                Show or hide ended sessions
  /                Filter by title, directory or branch (enter keeps it, esc clears it)
  r                Refresh now
  q, esc           Quit

Inside tmux, resuming or opening a shell makes a new tmux window. Outside tmux, the
board steps aside while the command runs and comes back when it exits.
```

## Where the data comes from

- `~/.claude/sessions/<pid>.json`: running sessions, with status (`idle` = waiting for you, `busy` = working) and tmux pane. Files whose process is gone are ignored.
- `~/.claude/projects/*/<session>.jsonl`: transcripts, for title, directory, branch, last prompt and reply, context size and cost. Only new bytes are read on each refresh.
- `git status` / `git diff HEAD` in the session's directory.

Set `CLAUDE_CONFIG_DIR` if your Claude Code config is not in `~/.claude`.

## Releasing

The version lives in `Cargo.toml`; changes are listed in [CHANGELOG.md](CHANGELOG.md).

1. Bump `version` in `Cargo.toml` and run `cargo build` to update `Cargo.lock`.
2. In `CHANGELOG.md`, rename "Unreleased" to the new version and date, and add a new empty "Unreleased".
3. Commit, then `git tag -a vX.Y.Z -m vX.Y.Z` and `git push origin main vX.Y.Z`.
