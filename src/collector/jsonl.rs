//! Incremental reader for Claude Code's `projects/**/*.jsonl` history.
//!
//! Format notes, checked against real files (Claude Code, Dec 2026):
//! - Usage lives on lines with `type: "assistant"` under `message.usage`
//!   (`input_tokens`, `output_tokens`, `cache_read_input_tokens`,
//!   `cache_creation_input_tokens`), next to `timestamp` (RFC 3339, UTC),
//!   `sessionId`, `requestId`, `message.id` and `message.model`.
//! - One API response is usually written as several lines (one per content
//!   block) that repeat the same usage, so lines are de-duplicated on
//!   `message.id` + `requestId`, across all files (resumed sessions copy lines).
//! - Claude Code writes local placeholder replies with model `<synthetic>`;
//!   those are not API usage and are skipped.
//!
//! The format is not an official API, so parsing is tolerant: broken JSON,
//! unknown fields or odd value types make a line be skipped, never a crash.

use chrono::{DateTime, Local};
use serde::{Deserialize, Deserializer};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// One API response's token usage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageEvent {
    pub ts: DateTime<Local>,
    pub session_id: String,
    pub model: String,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl UsageEvent {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }
}

/// A parsed usage line plus the key used to drop repeated lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedLine {
    /// `message.id` + `requestId`; `None` when the line has no `message.id`.
    pub dedupe_key: Option<String>,
    pub event: UsageEvent,
}

#[derive(Deserialize)]
struct RawLine {
    #[serde(rename = "type")]
    kind: Option<String>,
    timestamp: Option<String>,
    #[serde(rename = "sessionId")]
    session_id: Option<String>,
    #[serde(rename = "requestId")]
    request_id: Option<String>,
    message: Option<RawMessage>,
}

#[derive(Deserialize)]
struct RawMessage {
    id: Option<String>,
    model: Option<String>,
    usage: Option<RawUsage>,
}

#[derive(Deserialize)]
struct RawUsage {
    #[serde(default, deserialize_with = "lenient_u64")]
    input_tokens: u64,
    #[serde(default, deserialize_with = "lenient_u64")]
    output_tokens: u64,
    #[serde(default, deserialize_with = "lenient_u64")]
    cache_read_input_tokens: u64,
    #[serde(default, deserialize_with = "lenient_u64")]
    cache_creation_input_tokens: u64,
}

/// Accepts integers, floats or null; anything else counts as 0.
fn lenient_u64<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_u64()
        .or_else(|| v.as_f64().filter(|f| *f > 0.0).map(|f| f as u64))
        .unwrap_or(0))
}

/// Parses one JSONL line. Returns `None` for anything that is not an
/// assistant line with usage.
pub fn parse_line(line: &str) -> Option<ParsedLine> {
    // Cheap pre-filter: most lines (user turns, tool results, snapshots) have no usage.
    if !line.contains("\"usage\"") {
        return None;
    }
    let raw: RawLine = serde_json::from_str(line).ok()?;
    if raw.kind.as_deref() != Some("assistant") {
        return None;
    }
    let msg = raw.message?;
    let usage = msg.usage?;
    let model = msg.model.filter(|m| !m.is_empty() && !m.starts_with('<'))?;
    let ts = DateTime::parse_from_rfc3339(raw.timestamp.as_deref()?)
        .ok()?
        .with_timezone(&Local);

    let dedupe_key = msg
        .id
        .map(|id| format!("{id}:{}", raw.request_id.as_deref().unwrap_or("")));

    Some(ParsedLine {
        dedupe_key,
        event: UsageEvent {
            ts,
            session_id: raw.session_id.unwrap_or_default(),
            model,
            input: usage.input_tokens,
            output: usage.output_tokens,
            cache_read: usage.cache_read_input_tokens,
            cache_write: usage.cache_creation_input_tokens,
        },
    })
}

/// Reads JSONL files incrementally: remembers a byte offset per file and only
/// reads lines appended since the last call. A trailing line without `\n` is
/// treated as still being written and is read on a later call.
#[derive(Debug, Default)]
pub struct JsonlReader {
    offsets: HashMap<PathBuf, u64>,
    seen: HashSet<String>,
}

impl JsonlReader {
    pub fn new() -> Self {
        Self::default()
    }

    /// Byte offset already consumed for `path`.
    pub fn offset(&self, path: &Path) -> Option<u64> {
        self.offsets.get(path).copied()
    }

    /// Reads new lines from every `*.jsonl` file under `root` (recursive).
    /// Files that cannot be read are skipped.
    pub fn scan_dir(&mut self, root: &Path) -> Vec<UsageEvent> {
        let mut files = Vec::new();
        collect_jsonl(root, &mut files);
        files.sort();
        let mut events = Vec::new();
        for path in files {
            if let Ok(mut new) = self.read_file(&path) {
                events.append(&mut new);
            }
        }
        events
    }

    /// Reads lines appended to `path` since the last call.
    pub fn read_file(&mut self, path: &Path) -> io::Result<Vec<UsageEvent>> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        let mut offset = self.offsets.get(path).copied().unwrap_or(0);
        if len < offset {
            // File was truncated or replaced: start over. De-duplication keeps
            // lines that were already counted from being counted twice.
            offset = 0;
        }
        if len == offset {
            self.offsets.insert(path.to_path_buf(), offset);
            return Ok(Vec::new());
        }

        let mut reader = BufReader::with_capacity(64 * 1024, file);
        reader.seek(SeekFrom::Start(offset))?;

        let mut events = Vec::new();
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let n = reader.read_until(b'\n', &mut buf)?;
            if n == 0 || buf.last() != Some(&b'\n') {
                break; // end of file, or a line that is not finished yet
            }
            offset += n as u64;
            let Ok(line) = std::str::from_utf8(&buf) else {
                continue;
            };
            if let Some(parsed) = parse_line(line.trim_end()) {
                if let Some(key) = parsed.dedupe_key {
                    if !self.seen.insert(key) {
                        continue;
                    }
                }
                events.push(parsed.event);
            }
        }
        self.offsets.insert(path.to_path_buf(), offset);
        Ok(events)
    }
}

fn collect_jsonl(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        let path = entry.path();
        if ft.is_dir() {
            collect_jsonl(&path, out);
        } else if ft.is_file() && path.extension().is_some_and(|e| e == "jsonl") {
            out.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = r#"{"type":"assistant","timestamp":"2026-11-25T00:50:26.853Z","sessionId":"s1","requestId":"req_1","message":{"id":"msg_1","model":"claude-opus-5-5","content":[],"usage":{"input_tokens":2,"cache_creation_input_tokens":300,"cache_read_input_tokens":4000,"output_tokens":50,"service_tier":"standard"}}}"#;

    #[test]
    fn parses_assistant_usage() {
        let p = parse_line(LINE).unwrap();
        assert_eq!(p.dedupe_key.as_deref(), Some("msg_1:req_1"));
        let e = p.event;
        assert_eq!(e.model, "claude-opus-5-5");
        assert_eq!(e.session_id, "s1");
        assert_eq!(
            (e.input, e.output, e.cache_read, e.cache_write),
            (2, 50, 4000, 300)
        );
        assert_eq!(e.total(), 4352);
        assert_eq!(
            e.ts.with_timezone(&chrono::Utc).to_rfc3339(),
            "2026-11-25T00:50:26.853+00:00"
        );
    }

    #[test]
    fn skips_non_usage_lines() {
        assert!(parse_line("").is_none());
        assert!(parse_line("{not json").is_none());
        assert!(parse_line(r#"{"type":"user","message":{"role":"user"}}"#).is_none());
        let synthetic = LINE.replace("claude-opus-5-5", "<synthetic>");
        assert!(parse_line(&synthetic).is_none());
        let user = LINE.replace(r#""type":"assistant""#, r#""type":"user""#);
        assert!(parse_line(&user).is_none());
        let no_ts = LINE.replace(r#""timestamp":"2026-11-25T00:50:26.853Z","#, "");
        assert!(parse_line(&no_ts).is_none());
    }

    #[test]
    fn tolerates_odd_token_values() {
        let odd = LINE
            .replace(r#""input_tokens":2"#, r#""input_tokens":null"#)
            .replace(r#""output_tokens":50"#, r#""output_tokens":50.0"#);
        let e = parse_line(&odd).unwrap().event;
        assert_eq!((e.input, e.output), (0, 50));
    }
}
