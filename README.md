# agents

A terminal board of your Claude Code sessions: which ones are waiting for you, which are working, and what each one changed.

> **Disclaimer:** made with AI as a personal tool. It reads files Claude Code writes under `~/.claude`, whose format isn't a public API and may change. Nothing leaves your machine.

```sh
cargo install --path .
agents
```

## Usage

```
agents            the board (refreshes every 2 seconds)
agents --list     print the sessions once and exit (tab-separated, for scripts / status bars)
agents --days N   only show ended sessions from the last N days (default: all)
agents --no-bell  don't ring the bell when a session starts waiting for you

Keys
  ↑↓ / j k   move              enter   go to a running session (tmux) or resume an ended one
  d          diff in a pager   s       shell in the session's directory
  e          show/hide ended   /       filter by title, directory or branch
  r          refresh now       q       quit
```

Inside tmux, `enter` switches to the session's pane, and resuming or opening a shell makes a new window. Outside tmux, the board steps aside while the command runs and comes back when it exits.

## Where the data comes from

- `~/.claude/sessions/<pid>.json`: running sessions, with status (`idle` = waiting for you, `busy` = working) and tmux pane. Files whose process is gone are ignored.
- `~/.claude/projects/*/<session>.jsonl`: transcripts, for title, directory, branch, last prompt and reply, context size and cost. Only new bytes are read on each refresh.
- `git status` / `git diff HEAD` in the session's directory.

Set `CLAUDE_CONFIG_DIR` if your Claude Code config is not in `~/.claude`.
# agents
