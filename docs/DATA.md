# Where the data comes from

- `~/.claude/sessions/<pid>.json`: running sessions, with status (`idle` = waiting for you, `busy` = working) and tmux pane. Files whose process is gone are ignored.
- `~/.claude/projects/*/<session>.jsonl`: transcripts, for title, directory, branch, last prompt and reply, context size and cost. Only new bytes are read on each refresh.
- `git status` / `git diff HEAD` in the session's directory.
