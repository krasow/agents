// The board's state and what each key does to it.

use std::collections::HashMap;
use std::io::Write;
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::widgets::TableState;

use crate::actions::{self, Action};
use crate::git::{self, GitStatus};
use crate::sessions::{Scanner, Session, State};

/// git status is re-run at most this often per directory.
const GIT_REFRESH: Duration = Duration::from_secs(5);

pub struct App {
    scanner: Scanner,
    pub sessions: Vec<Session>,
    pub table_state: TableState,
    /// The selected session's id, so the selection survives re-sorting.
    selected_id: Option<String>,
    pub show_ended: bool,
    pub days: Option<i64>,
    pub filter: String,
    pub filtering: bool,
    pub message: String,
    /// Id of the session waiting for y/N before it is deleted.
    confirm_delete: Option<String>,
    pub quit: bool,
    ring_bell: bool,
    git_cache: HashMap<String, (Instant, Option<GitStatus>)>,
}

impl App {
    pub fn new(days: Option<i64>, ring_bell: bool) -> Self {
        let mut app = App {
            scanner: Scanner::new(),
            sessions: Vec::new(),
            table_state: TableState::default(),
            selected_id: None,
            show_ended: true,
            days,
            filter: String::new(),
            filtering: false,
            message: String::new(),
            confirm_delete: None,
            quit: false,
            ring_bell,
            git_cache: HashMap::new(),
        };
        app.refresh();
        app
    }

    pub fn refresh(&mut self) {
        let previous: HashMap<String, State> = self.sessions.iter().map(|s| (s.id.clone(), s.state())).collect();
        self.sessions = self.scanner.scan(self.days);

        // Ring the terminal bell when a session finishes working and starts waiting for you.
        // (tmux marks the window; most terminals flash or notify.)
        let newly_waiting = self
            .sessions
            .iter()
            .any(|s| s.state() == State::NeedsYou && previous.get(&s.id) == Some(&State::Working));
        if newly_waiting && self.ring_bell {
            print!("\x07");
            let _ = std::io::stdout().flush();
        }
        self.restore_selection();
    }

    pub fn visible_sessions(&self) -> Vec<&Session> {
        let filter = self.filter.to_lowercase();
        self.sessions
            .iter()
            .filter(|s| self.show_ended || s.state() != State::Ended)
            .filter(|s| {
                filter.is_empty()
                    || [s.title.as_str(), s.cwd.as_str(), s.branch.as_deref().unwrap_or("")]
                        .iter()
                        .any(|field| field.to_lowercase().contains(&filter))
            })
            .collect()
    }

    pub fn selected_session(&self) -> Option<&Session> {
        let index = self.table_state.selected()?;
        self.visible_sessions().get(index).copied()
    }

    /// git status of `dir`, cached for a few seconds.
    pub fn git_status(&mut self, dir: &str) -> Option<&GitStatus> {
        let stale = self.git_cache.get(dir).map_or(true, |(checked, _)| checked.elapsed() > GIT_REFRESH);
        if stale {
            self.git_cache.insert(dir.to_string(), (Instant::now(), git::status(dir)));
        }
        self.git_cache.get(dir).and_then(|(_, status)| status.as_ref())
    }

    /// After a refresh, select the same session again (or the first one).
    fn restore_selection(&mut self) {
        let visible = self.visible_sessions();
        let index = self
            .selected_id
            .as_ref()
            .and_then(|id| visible.iter().position(|s| &s.id == id))
            .or(if visible.is_empty() { None } else { Some(0) });
        self.selected_id = index.map(|i| visible[i].id.clone());
        self.table_state.select(index);
    }

    fn move_selection(&mut self, step: isize) {
        let count = self.visible_sessions().len();
        if count == 0 {
            return;
        }
        let current = self.table_state.selected().unwrap_or(0) as isize;
        let index = (current + step).clamp(0, count as isize - 1) as usize;
        self.selected_id = Some(self.visible_sessions()[index].id.clone());
        self.table_state.select(Some(index));
    }

    /// Handles a key. Returns a command to run in the terminal, if the key asked for one.
    pub fn handle_key(&mut self, key: KeyEvent) -> Option<std::process::Command> {
        self.message.clear();
        if let Some(id) = self.confirm_delete.take() {
            self.answer_delete(&id, key.code == KeyCode::Char('y'));
            return None;
        }
        if self.filtering {
            self.handle_filter_key(key);
            return None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.quit = true;
            return None;
        }

        let action = match key.code {
            KeyCode::Char('q') | KeyCode::Esc => {
                self.quit = true;
                None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.move_selection(1);
                None
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.move_selection(-1);
                None
            }
            KeyCode::Home | KeyCode::Char('g') => {
                self.move_selection(isize::MIN / 2);
                None
            }
            KeyCode::End | KeyCode::Char('G') => {
                self.move_selection(isize::MAX / 2);
                None
            }
            KeyCode::Char('e') => {
                self.show_ended = !self.show_ended;
                self.restore_selection();
                None
            }
            KeyCode::Char('/') => {
                self.filtering = true;
                None
            }
            KeyCode::Char('r') => {
                self.git_cache.clear();
                self.refresh();
                None
            }
            KeyCode::Enter => self.selected_session().map(actions::open_session),
            KeyCode::Char('d') => self.selected_session().map(actions::show_diff),
            KeyCode::Char('s') => self.selected_session().map(actions::open_shell),
            KeyCode::Char('x') => {
                self.ask_delete();
                None
            }
            _ => None,
        };

        match action {
            Some(Action::Message(text)) => {
                self.message = text;
                None
            }
            Some(Action::RunHere(command)) => Some(command),
            None => None,
        }
    }

    /// `x`: asks before deleting the selected session (ended sessions only).
    fn ask_delete(&mut self) {
        let Some(session) = self.selected_session() else { return };
        if session.state() != State::Ended {
            self.message = "can't delete a running session".into();
            return;
        }
        let (id, title) = (session.id.clone(), session.title.clone());
        self.message = format!("delete \"{title}\" for good? it can't be resumed after. [y/N]");
        self.confirm_delete = Some(id);
    }

    fn answer_delete(&mut self, id: &str, yes: bool) {
        if !yes {
            self.message = "nothing deleted".into();
            return;
        }
        let Some(session) = self.sessions.iter().find(|s| s.id == id).cloned() else { return };
        self.message = match self.scanner.delete(&session) {
            Ok(()) => format!("deleted \"{}\"", session.title),
            Err(error) => error,
        };
        // Keep the cursor at the same row rather than jumping to the top.
        let index = self.table_state.selected().unwrap_or(0);
        self.refresh();
        let visible = self.visible_sessions();
        if !visible.is_empty() {
            let index = index.min(visible.len() - 1);
            self.selected_id = Some(visible[index].id.clone());
            self.table_state.select(Some(index));
        }
    }

    fn handle_filter_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Enter => self.filtering = false,
            KeyCode::Esc => {
                self.filtering = false;
                self.filter.clear();
            }
            KeyCode::Backspace => {
                self.filter.pop();
            }
            KeyCode::Char(c) => self.filter.push(c),
            _ => {}
        }
        self.restore_selection();
    }
}

/// When the board should next re-read the session files.
pub struct Ticker {
    every: Duration,
    last: Instant,
}

impl Ticker {
    pub fn new(every: Duration) -> Self {
        Ticker { every, last: Instant::now() }
    }

    pub fn due(&mut self) -> bool {
        if self.last.elapsed() >= self.every {
            self.last = Instant::now();
            true
        } else {
            false
        }
    }
}
