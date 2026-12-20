// What the keys do: jump to a session, resume one, look at its diff, open a shell.
//
// Inside tmux, things open in tmux windows and the board keeps running.
// Outside tmux, the board steps aside, runs the command in this terminal,
// and comes back when it exits.

use std::process::Command;

use crate::sessions::{Session, State};

pub enum Action {
    /// Show this text in the status line.
    Message(String),
    /// Leave the board, run this in the terminal, then come back.
    RunHere(Command),
}

fn inside_tmux() -> bool {
    std::env::var_os("TMUX").is_some()
}

/// Enter: go to a running session, or resume an ended one.
pub fn open_session(session: &Session) -> Action {
    match (&session.live, session.state()) {
        (Some(live), _) => match &live.tmux {
            Some(location) if inside_tmux() => jump_to_tmux_pane(location),
            Some(location) => {
                let tmux_session = location.rsplit_once(':').map_or(location.as_str(), |(s, _)| s);
                Action::Message(format!("Running in tmux; attach with: tmux attach -t {tmux_session}"))
            }
            None => Action::Message(format!("Running in another terminal (pid {}), not in tmux", live.pid)),
        },
        (None, State::Ended) => resume(session),
        (None, _) => Action::Message("Nothing to open".into()),
    }
}

/// `location` looks like "work:@3.%7": tmux session, window id, pane id.
fn jump_to_tmux_pane(location: &str) -> Action {
    let Some((tmux_session, window_and_pane)) = location.rsplit_once(':') else {
        return Action::Message(format!("Unrecognized tmux location {location}"));
    };
    let (window, pane) = window_and_pane.split_once('.').unwrap_or((window_and_pane, ""));
    let mut steps = vec![vec!["switch-client", "-t", tmux_session], vec!["select-window", "-t", window]];
    if !pane.is_empty() {
        steps.push(vec!["select-pane", "-t", pane]);
    }
    for step in steps {
        let ok = Command::new("tmux").args(&step).status().map(|s| s.success()).unwrap_or(false);
        if !ok {
            return Action::Message(format!("tmux {} failed (window closed?)", step.join(" ")));
        }
    }
    Action::Message(String::new())
}

fn resume(session: &Session) -> Action {
    if session.cwd.is_empty() {
        return Action::Message("Unknown working directory; can't resume".into());
    }
    if inside_tmux() {
        let ok = Command::new("tmux")
            .args(["new-window", "-c", &session.cwd, "-n", &short_name(session), "claude", "--resume", &session.id])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        Action::Message(if ok { "Resumed in a new tmux window".into() } else { "tmux new-window failed".into() })
    } else {
        let mut command = Command::new("claude");
        command.args(["--resume", &session.id]).current_dir(&session.cwd);
        Action::RunHere(command)
    }
}

/// d: uncommitted changes in the session's directory, in a pager.
pub fn show_diff(session: &Session) -> Action {
    if session.cwd.is_empty() {
        return Action::Message("Unknown working directory".into());
    }
    let mut command = Command::new("sh");
    command
        .args(["-c", "git diff HEAD --color=always | ${PAGER:-less -R}"])
        .current_dir(&session.cwd);
    Action::RunHere(command)
}

/// s: a shell in the session's directory.
pub fn open_shell(session: &Session) -> Action {
    if session.cwd.is_empty() {
        return Action::Message("Unknown working directory".into());
    }
    if inside_tmux() {
        let ok = Command::new("tmux")
            .args(["new-window", "-c", &session.cwd])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        Action::Message(if ok { String::new() } else { "tmux new-window failed".into() })
    } else {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "sh".into());
        let mut command = Command::new(shell);
        command.current_dir(&session.cwd);
        Action::RunHere(command)
    }
}

/// tmux window name: the repo folder, e.g. "rejected".
fn short_name(session: &Session) -> String {
    session.cwd.rsplit('/').next().unwrap_or("claude").to_string()
}
