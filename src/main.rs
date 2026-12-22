// agents: a terminal board of your Claude Code sessions.
//
//   agents            the board (refreshes every 2 seconds)
//   agents --list     print the sessions once and exit (for scripts / status bars)
//   agents --days 7   only show ended sessions from the last 7 days (default: all)
//   agents --no-bell  don't ring the bell when a session starts waiting for you

mod actions;
mod app;
mod git;
mod sessions;
mod ui;

use std::time::Duration;

use ratatui::crossterm::event::{self, Event, KeyEventKind};

use app::{App, Ticker};
use sessions::{Scanner, State};

const HELP: &str = "\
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
";

const REFRESH_EVERY: Duration = Duration::from_secs(2);

struct Options {
    days: Option<i64>,
    list: bool,
    bell: bool,
}

fn main() {
    let options = parse_args();
    if options.list {
        print_list(options.days);
        return;
    }
    if let Err(error) = run_board(options) {
        eprintln!("agents: {error}");
        std::process::exit(1);
    }
}

fn parse_args() -> Options {
    let mut options = Options { days: None, list: false, bell: true };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--list" | "-l" => options.list = true,
            "--no-bell" => options.bell = false,
            "--days" | "-d" => match args.next().and_then(|n| n.parse().ok()) {
                Some(days) => options.days = Some(days),
                None => fail("--days needs a number"),
            },
            "--version" | "-V" => {
                println!("agents {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--help" | "-h" => {
                println!("{HELP}");
                std::process::exit(0);
            }
            other => fail(&format!("unknown option {other} (try --help)")),
        }
    }
    options
}

fn fail(message: &str) -> ! {
    eprintln!("agents: {message}");
    std::process::exit(2);
}

fn run_board(options: Options) -> std::io::Result<()> {
    let mut app = App::new(options.days, options.bell);
    let mut terminal = ratatui::init();
    let mut ticker = Ticker::new(REFRESH_EVERY);

    let result = loop {
        if let Err(error) = terminal.draw(|frame| ui::draw(frame, &mut app)) {
            break Err(error);
        }
        if app.quit {
            break Ok(());
        }
        if event::poll(Duration::from_millis(250))? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    if let Some(mut command) = app.handle_key(key) {
                        // Hand the terminal to the command (pager, shell, claude), then take it back.
                        ratatui::restore();
                        if let Err(error) = command.status() {
                            eprintln!("agents: couldn't run {:?}: {error}", command.get_program());
                            std::thread::sleep(Duration::from_secs(2));
                        }
                        terminal = ratatui::init();
                        terminal.clear()?;
                        app.refresh();
                    }
                }
            }
        }
        if ticker.due() {
            app.refresh();
        }
    };

    ratatui::restore();
    result
}

/// One line per session, tab-separated: state, last active, repo, title.
fn print_list(days: Option<i64>) {
    for session in Scanner::new().scan(days) {
        let state = match session.state() {
            State::NeedsYou => "needs-you".to_string(),
            State::Working => "working".to_string(),
            State::Other(status) => status,
            State::Ended => "ended".to_string(),
        };
        let active = ui::activity(&session);
        println!("{state}\t{active}\t{}\t{}", ui::repo_name(&session.cwd), session.title);
    }
}
