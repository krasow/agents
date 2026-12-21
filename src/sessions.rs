// Finds Claude Code sessions and summarizes them.
//
// Two sources, both written by Claude Code itself:
//   ~/.claude/sessions/<pid>.json      one file per running session: pid, status (busy/idle), tmux pane
//   ~/.claude/projects/<dir>/<id>.jsonl the full transcript of every session, running or not
//
// Transcripts can be tens of MB, so each one is read once and then only the
// bytes appended since the last refresh are parsed.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use chrono::{DateTime, TimeZone, Utc};
use serde_json::Value;

/// What a session is doing right now, in the order the board sorts them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    /// Running and waiting for your input.
    NeedsYou,
    /// Running and busy.
    Working,
    /// Running, with a status this tool doesn't know about.
    Other(String),
    /// Not running any more (can be resumed).
    Ended,
}

/// A session that is running right now, from ~/.claude/sessions/<pid>.json.
#[derive(Clone, Debug)]
pub struct Live {
    pub pid: u32,
    pub status: String,
    pub status_since: Option<DateTime<Utc>>,
    /// tmux location like "work:@3.%7" (session:window.pane), if it runs in tmux.
    pub tmux: Option<String>,
    pub name: Option<String>,
    pub cwd: Option<String>,
}

/// Everything the board shows about one session.
#[derive(Clone, Debug)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub branch: Option<String>,
    pub last_active: Option<DateTime<Utc>>,
    pub last_prompt: Option<String>,
    pub last_reply: Option<String>,
    /// Tokens in the context window as of the last reply.
    pub context_tokens: u64,
    /// Number of prompts you typed.
    pub prompts: u32,
    pub cost_usd: Option<f64>,
    pub live: Option<Live>,
    /// The transcript file, if it has one yet.
    pub transcript: Option<PathBuf>,
}

impl Session {
    pub fn state(&self) -> State {
        match &self.live {
            None => State::Ended,
            Some(live) => match live.status.as_str() {
                "idle" => State::NeedsYou,
                "busy" => State::Working,
                other => State::Other(other.to_string()),
            },
        }
    }
}

/// What has been learned from one transcript so far.
#[derive(Default, Clone)]
struct TranscriptSummary {
    title: Option<String>,
    cwd: Option<String>,
    branch: Option<String>,
    last_active: Option<DateTime<Utc>>,
    last_prompt: Option<String>,
    last_reply: Option<String>,
    context_tokens: u64,
    prompts: u32,
    cost_usd: Option<f64>,
}

/// A transcript and how far into it we have read.
struct CachedTranscript {
    bytes_read: u64,
    summary: TranscriptSummary,
}

pub struct Scanner {
    claude_dir: PathBuf,
    cache: HashMap<PathBuf, CachedTranscript>,
}

impl Scanner {
    pub fn new() -> Self {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        let claude_dir = std::env::var("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| Path::new(&home).join(".claude"));
        Scanner { claude_dir, cache: HashMap::new() }
    }

    /// All sessions, or with `days`, only running ones plus those active in the last `days` days.
    pub fn scan(&mut self, days: Option<i64>) -> Vec<Session> {
        let live_sessions = self.read_live_sessions();
        let cutoff = days.map(|days| Utc::now() - chrono::Duration::days(days));

        let mut sessions = Vec::new();
        let mut seen_ids = std::collections::HashSet::new();

        for path in self.transcript_paths() {
            let id = file_stem(&path);
            let live = live_sessions.get(&id).cloned();
            let modified = fs::metadata(&path).and_then(|m| m.modified()).ok().map(DateTime::<Utc>::from);
            let recent = match (cutoff, modified) {
                (None, _) => true,
                (Some(cutoff), Some(time)) => time >= cutoff,
                (Some(_), None) => false,
            };
            if live.is_none() && !recent {
                continue;
            }
            let summary = self.read_transcript(&path);
            seen_ids.insert(id.clone());
            let mut session = build_session(id, Some(summary), live);
            session.transcript = Some(path);
            sessions.push(session);
        }

        // A session that has just started may not have a transcript yet.
        for (id, live) in live_sessions {
            if !seen_ids.contains(&id) {
                sessions.push(build_session(id, None, Some(live)));
            }
        }

        sessions.sort_by(|a, b| a.state().cmp(&b.state()).then(b.last_active.cmp(&a.last_active)));
        sessions
    }

    /// Deletes an ended session for good: its transcript and the folder next to it with the
    /// same name (subagent transcripts and tool output), if there is one.
    pub fn delete(&mut self, session: &Session) -> Result<(), String> {
        if session.live.is_some() {
            return Err("can't delete a running session".into());
        }
        let Some(path) = &session.transcript else {
            return Err("this session has no transcript".into());
        };
        fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let folder = path.with_extension("");
        if folder.is_dir() {
            fs::remove_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        }
        self.cache.remove(path);
        Ok(())
    }

    /// session id -> running session. Stale files (process gone) are skipped.
    fn read_live_sessions(&self) -> HashMap<String, Live> {
        let mut live = HashMap::new();
        let Ok(entries) = fs::read_dir(self.claude_dir.join("sessions")) else {
            return live;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Some(json) = fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else {
                continue;
            };
            let (Some(pid), Some(session_id)) = (json["pid"].as_u64(), json["sessionId"].as_str()) else {
                continue;
            };
            if !process_is_running(pid as u32, json["procStart"].as_str()) {
                continue;
            }
            live.insert(
                session_id.to_string(),
                Live {
                    pid: pid as u32,
                    status: json["status"].as_str().unwrap_or("unknown").to_string(),
                    status_since: json["statusUpdatedAt"].as_i64().and_then(|ms| Utc.timestamp_millis_opt(ms).single()),
                    tmux: json["tmux"].as_str().filter(|s| !s.is_empty()).map(String::from),
                    name: json["name"].as_str().map(String::from),
                    cwd: json["cwd"].as_str().map(String::from),
                },
            );
        }
        live
    }

    /// Every ~/.claude/projects/*/*.jsonl file.
    fn transcript_paths(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        let Ok(projects) = fs::read_dir(self.claude_dir.join("projects")) else {
            return paths;
        };
        for project in projects.flatten() {
            let Ok(files) = fs::read_dir(project.path()) else { continue };
            for file in files.flatten() {
                let path = file.path();
                if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                    paths.push(path);
                }
            }
        }
        paths
    }

    /// Reads whatever was appended to the transcript since last time.
    fn read_transcript(&mut self, path: &Path) -> TranscriptSummary {
        let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let cached = self.cache.entry(path.to_path_buf()).or_insert_with(|| CachedTranscript {
            bytes_read: 0,
            summary: TranscriptSummary::default(),
        });
        if size < cached.bytes_read {
            // The file was rewritten: start over.
            cached.bytes_read = 0;
            cached.summary = TranscriptSummary::default();
        }
        if size == cached.bytes_read {
            return cached.summary.clone();
        }

        let mut new_bytes = Vec::new();
        if let Ok(mut file) = File::open(path) {
            if file.seek(SeekFrom::Start(cached.bytes_read)).is_ok() {
                let _ = file.read_to_end(&mut new_bytes);
            }
        }
        // Only use complete lines; a half-written last line is read next time.
        let complete = match new_bytes.iter().rposition(|&b| b == b'\n') {
            Some(last_newline) => &new_bytes[..=last_newline],
            None => &[][..],
        };
        for line in complete.split(|&b| b == b'\n') {
            if let Ok(record) = serde_json::from_slice::<Value>(line) {
                apply_record(&mut cached.summary, &record);
            }
        }
        cached.bytes_read += complete.len() as u64;
        cached.summary.clone()
    }
}

/// Updates the summary with one transcript line. Unknown record types are ignored,
/// so new Claude Code versions don't break the board.
fn apply_record(summary: &mut TranscriptSummary, record: &Value) {
    if let Some(time) = record["timestamp"].as_str().and_then(|t| DateTime::parse_from_rfc3339(t).ok()) {
        let time = time.with_timezone(&Utc);
        if summary.last_active.map_or(true, |last| time > last) {
            summary.last_active = Some(time);
        }
    }
    // Messages from subagents are in the same file; they aren't the main conversation.
    if record["isSidechain"].as_bool() == Some(true) {
        return;
    }
    if let Some(cwd) = record["cwd"].as_str() {
        summary.cwd = Some(cwd.to_string());
    }
    if let Some(branch) = record["gitBranch"].as_str().filter(|b| !b.is_empty() && *b != "HEAD") {
        summary.branch = Some(branch.to_string());
    }

    match record["type"].as_str().unwrap_or("") {
        "ai-title" => summary.title = record["aiTitle"].as_str().map(String::from),
        "cost-state" => summary.cost_usd = record["totalCostUSD"].as_f64(),
        "user" => {
            if record["isMeta"].as_bool() == Some(true) {
                return;
            }
            // A typed prompt is a plain string; tool results are lists.
            if let Some(text) = record["message"]["content"].as_str() {
                if let Some(prompt) = typed_prompt(text) {
                    summary.last_prompt = Some(prompt);
                    summary.prompts += 1;
                }
            }
        }
        "assistant" => {
            let message = &record["message"];
            let usage = &message["usage"];
            let context = ["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"]
                .iter()
                .map(|key| usage[key].as_u64().unwrap_or(0))
                .sum::<u64>();
            if context > 0 {
                summary.context_tokens = context;
            }
            if let Some(blocks) = message["content"].as_array() {
                let text: Vec<&str> = blocks
                    .iter()
                    .filter(|block| block["type"] == "text")
                    .filter_map(|block| block["text"].as_str())
                    .collect();
                if !text.is_empty() {
                    summary.last_reply = Some(text.join("\n").trim().to_string());
                }
            }
        }
        _ => {}
    }
}

/// The prompt as you typed it, or None for messages Claude Code adds itself
/// (slash-command output, reminders, notifications), which start with a <tag>.
/// Pasted blocks are shortened to "[pasted N lines]".
fn typed_prompt(text: &str) -> Option<String> {
    let text = text.trim();
    const PASTE_START: &str = "<pasted_content";
    const PASTE_END: &str = "</pasted_content";
    if text.starts_with('<') && !text.starts_with(PASTE_START) {
        return None;
    }
    let mut prompt = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(PASTE_START) {
        prompt.push_str(&rest[..start]);
        let after_start = &rest[start..];
        let Some(end) = after_start.find(PASTE_END) else { break };
        let block_end = after_start[end..].find('>').map_or(after_start.len(), |i| end + i + 1);
        let lines = after_start[..end].lines().count().saturating_sub(1);
        prompt.push_str(&format!("[pasted {lines} lines] "));
        rest = &after_start[block_end..];
    }
    prompt.push_str(rest);
    Some(prompt.trim().to_string())
}

fn build_session(id: String, summary: Option<TranscriptSummary>, live: Option<Live>) -> Session {
    let summary = summary.unwrap_or_default();
    let live_name = live.as_ref().and_then(|l| l.name.clone());
    let live_cwd = live.as_ref().and_then(|l| l.cwd.clone());
    let title = summary
        .title
        .or(live_name)
        .or_else(|| summary.last_prompt.as_ref().map(|p| first_line(p, 60)))
        .unwrap_or_else(|| "(new session)".into());
    Session {
        id,
        title,
        cwd: summary.cwd.or(live_cwd).unwrap_or_default(),
        branch: summary.branch,
        last_active: summary.last_active,
        last_prompt: summary.last_prompt,
        last_reply: summary.last_reply,
        context_tokens: summary.context_tokens,
        prompts: summary.prompts,
        cost_usd: summary.cost_usd,
        live,
        transcript: None,
    }
}

/// True if `pid` is alive and is the same process that wrote the session file
/// (pids get reused; procStart is the process start time from /proc/<pid>/stat).
fn process_is_running(pid: u32, expected_start: Option<&str>) -> bool {
    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        // No /proc (e.g. macOS): fall back to "the session file exists".
        return !Path::new("/proc").exists();
    };
    let Some(expected_start) = expected_start else { return true };
    // The process name (field 2) can contain spaces, so count fields after its closing ')'.
    // Start time is field 22 overall, which is index 19 after the name.
    let after_name = stat.rsplit_once(')').map(|(_, rest)| rest).unwrap_or("");
    after_name.split_whitespace().nth(19) == Some(expected_start)
}

fn file_stem(path: &Path) -> String {
    path.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string()
}

pub fn first_line(text: &str, max_chars: usize) -> String {
    let line = text.lines().next().unwrap_or("");
    if line.chars().count() > max_chars {
        format!("{}…", line.chars().take(max_chars - 1).collect::<String>())
    } else {
        line.to_string()
    }
}
