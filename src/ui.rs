// Drawing the board: header, session table, details of the selected session, key help.

use chrono::{DateTime, Utc};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Borders, Cell, Paragraph, Row, Table, Wrap};
use ratatui::Frame;

use crate::app::App;
use crate::git::GitStatus;
use crate::sessions::{first_line, Session, State};

pub fn draw(frame: &mut Frame, app: &mut App) {
    let [header, table, details, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Percentage(45),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    draw_header(frame, header, app);
    draw_table(frame, table, app);
    draw_details(frame, details, app);
    draw_footer(frame, footer, app);
}

fn draw_header(frame: &mut Frame, area: Rect, app: &App) {
    let count = |wanted: State| app.sessions.iter().filter(|s| s.state() == wanted).count();
    let needs_you = count(State::NeedsYou);
    let working = count(State::Working);
    let ended = count(State::Ended);

    let mut spans = vec![Span::from(" agents ").bold().reversed(), Span::raw("  ")];
    spans.push(Span::styled(format!("{needs_you} need you"), state_style(&State::NeedsYou)));
    spans.push(Span::raw(" · "));
    spans.push(Span::styled(format!("{working} working"), state_style(&State::Working)));
    spans.push(Span::raw(" · "));
    let ended_text = match (app.show_ended, app.days) {
        (true, Some(days)) => format!("{ended} ended in the last {days} days"),
        (true, None) => format!("{ended} ended"),
        (false, _) => format!("{ended} ended (hidden)"),
    };
    spans.push(Span::styled(ended_text, state_style(&State::Ended)));
    frame.render_widget(Line::from(spans), area);
}

fn draw_table(frame: &mut Frame, area: Rect, app: &mut App) {
    let rows: Vec<Row> = app
        .visible_sessions()
        .iter()
        .map(|session| {
            let state = session.state();
            Row::new(vec![
                Cell::from(state_label(&state)).style(state_style(&state)),
                Cell::from(session.title.clone()),
                Cell::from(repo_name(&session.cwd)),
                Cell::from(session.branch.clone().unwrap_or_default()),
                Cell::from(activity(session)),
                Cell::from(tokens(session.context_tokens)),
                Cell::from(session.cost_usd.map(|c| format!("${c:.2}")).unwrap_or_default()),
            ])
        })
        .collect();

    let widths = [
        Constraint::Length(11),
        Constraint::Fill(1),
        Constraint::Length(18),
        Constraint::Length(16),
        Constraint::Length(9),
        Constraint::Length(6),
        Constraint::Length(8),
    ];
    let header = Row::new(["", "Session", "Repo", "Branch", "Active", "Ctx", "Cost"]).style(Style::new().bold().dim());
    let table = Table::new(rows, widths)
        .header(header)
        .row_highlight_style(Style::new().bg(Color::DarkGray).add_modifier(Modifier::BOLD))
        .highlight_symbol("▶ ")
        .block(Block::new().borders(Borders::BOTTOM).border_style(Style::new().dim()));
    frame.render_stateful_widget(table, area, &mut app.table_state);
}

fn draw_details(frame: &mut Frame, area: Rect, app: &mut App) {
    let Some(session) = app.selected_session().cloned() else {
        let empty = if app.filter.is_empty() { "No sessions." } else { "No sessions match the filter." };
        frame.render_widget(Paragraph::new(empty).dim(), area);
        return;
    };
    let git = app.git_status(&session.cwd);

    let label = |text: &str| Span::styled(format!("{text:<8}"), Style::new().dim());
    let mut lines = vec![Line::from(Span::from(session.title.clone()).bold())];

    let mut where_line = vec![label("dir"), Span::raw(session.cwd.clone())];
    if let Some(live) = &session.live {
        where_line.push(Span::raw(format!("   pid {}", live.pid)).dim());
        if let Some(tmux) = &live.tmux {
            where_line.push(Span::raw(format!("   tmux {tmux}")).dim());
        }
    }
    lines.push(Line::from(where_line));
    lines.push(Line::from(vec![
        label("session"),
        Span::raw(session.id.clone()).dim(),
        Span::raw(format!("   {} prompt{}", session.prompts, if session.prompts == 1 { "" } else { "s" })).dim(),
    ]));

    if let Some(git) = git {
        lines.push(git_line(git, label("git")));
        for file in git.changed_files.iter().take(6) {
            lines.push(Line::from(vec![Span::raw("        "), Span::raw(file.clone()).dim()]));
        }
        if git.changed_files.len() > 6 {
            lines.push(Line::from(format!("        … {} more", git.changed_files.len() - 6)).dim());
        }
    }

    lines.push(Line::raw(""));
    if let Some(prompt) = &session.last_prompt {
        lines.push(Line::from(vec![label("you"), Span::raw(first_line(prompt, 300))]));
    }
    if let Some(reply) = &session.last_reply {
        lines.push(Line::from(label("claude")));
        for line in reply.lines() {
            // Replies are Markdown; drop the bold markers, which are noise in a terminal.
            lines.push(Line::from(format!("  {}", line.replace("**", ""))));
        }
    }

    frame.render_widget(Paragraph::new(Text::from(lines)).wrap(Wrap { trim: false }), area);
}

fn git_line(git: &GitStatus, label: Span<'static>) -> Line<'static> {
    let mut spans = vec![label, Span::raw(git.branch.clone().unwrap_or_else(|| "(detached)".into()))];
    if git.changed_files.is_empty() {
        spans.push(Span::raw("  clean").dim());
    } else {
        spans.push(Span::raw(format!("  {} changed  ", git.changed_files.len())));
        spans.push(Span::styled(format!("+{}", git.lines_added), Style::new().fg(Color::Green)));
        spans.push(Span::raw(" "));
        spans.push(Span::styled(format!("−{}", git.lines_removed), Style::new().fg(Color::Red)));
    }
    Line::from(spans)
}

fn draw_footer(frame: &mut Frame, area: Rect, app: &App) {
    let line = if app.filtering {
        Line::from(vec![Span::raw("/").bold(), Span::raw(app.filter.clone()), Span::raw("█")])
    } else if !app.message.is_empty() {
        Line::from(app.message.clone()).yellow()
    } else {
        let keys = [
            ("↑↓", "move"),
            ("enter", "go to / resume"),
            ("d", "diff"),
            ("s", "shell"),
            ("x", "delete"),
            ("e", "show ended"),
            ("/", "filter"),
            ("q", "quit"),
        ];
        let mut spans = Vec::new();
        for (key, what) in keys {
            spans.push(Span::raw(format!(" {key} ")).bold());
            spans.push(Span::raw(format!("{what} ")).dim());
        }
        Line::from(spans)
    };
    frame.render_widget(line, area);
}

fn state_label(state: &State) -> String {
    match state {
        State::NeedsYou => "● needs you".into(),
        State::Working => "◐ working".into(),
        State::Other(status) => format!("● {status}"),
        State::Ended => "○ ended".into(),
    }
}

fn state_style(state: &State) -> Style {
    match state {
        State::NeedsYou => Style::new().fg(Color::Red).bold(),
        State::Working => Style::new().fg(Color::Yellow),
        State::Other(_) => Style::new().fg(Color::Magenta),
        State::Ended => Style::new().dim(),
    }
}

/// How long it has been waiting for you, or since it last did anything.
pub fn activity(session: &Session) -> String {
    let live_since = session.live.as_ref().and_then(|live| live.status_since);
    let since = match session.state() {
        State::NeedsYou => live_since.or(session.last_active),
        _ => session.last_active.or(live_since),
    };
    since.map(ago).unwrap_or_default()
}

pub fn ago(time: DateTime<Utc>) -> String {
    let seconds = (Utc::now() - time).num_seconds().max(0);
    match seconds {
        0..=9 => "now".into(),
        10..=59 => format!("{seconds}s"),
        60..=3599 => format!("{}m", seconds / 60),
        3600..=86399 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86400),
    }
}

fn tokens(count: u64) -> String {
    match count {
        0 => String::new(),
        1..=999 => count.to_string(),
        _ => format!("{}k", count / 1000),
    }
}

pub fn repo_name(cwd: &str) -> String {
    cwd.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()
}
