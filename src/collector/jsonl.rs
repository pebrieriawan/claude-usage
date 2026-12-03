//! Incremental reader for Claude Code's `projects/**/*.jsonl` history.
//!
//! Format notes, checked against real files (Claude Code, Dec 2026):
//! - Every line that matters has `timestamp` (RFC 3339, UTC), `sessionId`,
//!   `type` and a unique `uuid`. Lines without `timestamp` (mode, file
//!   history snapshots) are skipped.
//! - Usage lives on `type: "assistant"` lines under `message.usage`
//!   (`input_tokens`, `output_tokens`, `cache_read_input_tokens`,
//!   `cache_creation_input_tokens`), next to `message.model`.
//! - One API response is written as several lines (one per content block)
//!   that each carry the response's usage. Claude Code's `/stats` adds up
//!   every one of those lines, and this reader does the same so the numbers
//!   match (checked: 7 and 30 days equal `/stats` to the token). Lines are
//!   only de-duplicated on `uuid`, so a line copied into another file is
//!   counted once.
//! - `/stats` counts `user`, `assistant`, `attachment` and `system` lines as
//!   messages (that is how it picks the most active day), and counts a session
//!   from any of its lines.
//! - Claude Code writes local placeholder replies with model `<synthetic>`;
//!   those count as messages but carry no API usage.
//!
//! The format is not an official API, so parsing is tolerant: broken JSON,
//! unknown fields or odd value types make a line be skipped, never a crash.

use chrono::{DateTime, Local};
use serde::{Deserialize, Deserializer};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// One timestamped line of the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageEvent {
    pub ts: DateTime<Local>,
    pub session_id: String,
    /// A `user`, `assistant`, `attachment` or `system` line: what `/stats`
    /// counts as a message.
    pub message: bool,
    /// API usage; only on `assistant` lines with a real model.
    pub usage: Option<Usage>,
}

/// Token usage carried by one assistant line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Usage {
    pub model: String,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl Usage {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }
}

/// A parsed line plus the key used to drop copies of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedLine {
    /// Hash of the line's `uuid`; `None` when it has none (never dropped).
    pub dedupe_key: Option<u64>,
    pub event: UsageEvent,
}

#[derive(Deserialize)]
struct RawLine {
    #[serde(rename = "type")]
    kind: Option<String>,
    timestamp: Option<String>,
    #[serde(rename = "sessionId")]
    session_id: Option<String>,
    uuid: Option<String>,
    message: Option<RawMessage>,
}

#[derive(Deserialize)]
struct RawMessage {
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

/// Parses one JSONL line. Returns `None` for broken lines and lines without
/// a valid `timestamp`.
pub fn parse_line(line: &str) -> Option<ParsedLine> {
    // Cheap pre-filter: snapshots and mode lines have no timestamp.
    if !line.contains("\"timestamp\"") {
        return None;
    }
    let raw: RawLine = serde_json::from_str(line).ok()?;
    let ts = DateTime::parse_from_rfc3339(raw.timestamp.as_deref()?)
        .ok()?
        .with_timezone(&Local);
    let kind = raw.kind.as_deref().unwrap_or("");
    let message = matches!(kind, "user" | "assistant" | "attachment" | "system");

    let usage = if kind == "assistant" {
        raw.message.and_then(|msg| {
            let u = msg.usage?;
            let model = msg.model.filter(|m| !m.is_empty() && !m.starts_with('<'))?;
            Some(Usage {
                model,
                input: u.input_tokens,
                output: u.output_tokens,
                cache_read: u.cache_read_input_tokens,
                cache_write: u.cache_creation_input_tokens,
            })
        })
    } else {
        None
    };

    // A 64-bit hash instead of the uuid text keeps the seen-set small.
    let dedupe_key = raw.uuid.filter(|u| !u.is_empty()).map(|u| {
        let mut h = DefaultHasher::new();
        u.hash(&mut h);
        h.finish()
    });

    Some(ParsedLine {
        dedupe_key,
        event: UsageEvent {
            ts,
            session_id: raw.session_id.unwrap_or_default(),
            message,
            usage,
        },
    })
}

/// Reads JSONL files incrementally: remembers a byte offset per file and only
/// reads lines appended since the last call. A trailing line without `\n` is
/// treated as still being written and is read on a later call.
#[derive(Debug, Default)]
pub struct JsonlReader {
    offsets: HashMap<PathBuf, u64>,
    seen: HashSet<u64>,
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

    const LINE: &str = r#"{"type":"assistant","uuid":"u-1","timestamp":"2026-11-25T00:50:26.853Z","sessionId":"s1","requestId":"req_1","message":{"id":"msg_1","model":"claude-opus-5-5","content":[],"usage":{"input_tokens":2,"cache_creation_input_tokens":300,"cache_read_input_tokens":4000,"output_tokens":50,"service_tier":"standard"}}}"#;

    #[test]
    fn parses_assistant_usage() {
        let p = parse_line(LINE).unwrap();
        assert!(p.dedupe_key.is_some());
        let e = p.event;
        assert!(e.message);
        assert_eq!(e.session_id, "s1");
        let u = e.usage.unwrap();
        assert_eq!(u.model, "claude-opus-5-5");
        assert_eq!(
            (u.input, u.output, u.cache_read, u.cache_write),
            (2, 50, 4000, 300)
        );
        assert_eq!(u.total(), 4352);
        assert_eq!(
            e.ts.with_timezone(&chrono::Utc).to_rfc3339(),
            "2026-11-25T00:50:26.853+00:00"
        );
    }

    #[test]
    fn dedupe_key_follows_uuid() {
        let a = parse_line(LINE).unwrap().dedupe_key;
        // Another content block of the same response: other uuid, other key.
        let b = parse_line(&LINE.replace("u-1", "u-2")).unwrap().dedupe_key;
        assert_ne!(a, b);
        // A copy of the same line: same key.
        assert_eq!(a, parse_line(LINE).unwrap().dedupe_key);
        let no_uuid = LINE.replace(r#""uuid":"u-1","#, "");
        assert_eq!(parse_line(&no_uuid).unwrap().dedupe_key, None);
    }

    #[test]
    fn line_kinds() {
        assert!(parse_line("").is_none());
        assert!(parse_line("{not json").is_none());
        assert!(parse_line(r#"{"type":"mode","sessionId":"s"}"#).is_none());
        let no_ts = LINE.replace(r#""timestamp":"2026-11-25T00:50:26.853Z","#, "");
        assert!(parse_line(&no_ts).is_none());

        let kind = |t: &str| {
            let e = parse_line(&LINE.replace(r#""type":"assistant""#, &format!(r#""type":"{t}""#)))
                .unwrap()
                .event;
            (e.message, e.usage.is_some())
        };
        assert_eq!(kind("user"), (true, false)); // usage only counts on assistant lines
        assert_eq!(kind("attachment"), (true, false));
        assert_eq!(kind("system"), (true, false));
        assert_eq!(kind("queue-operation"), (false, false));

        let synthetic = parse_line(&LINE.replace("claude-opus-5-5", "<synthetic>")).unwrap();
        assert!(synthetic.event.message);
        assert!(synthetic.event.usage.is_none());
    }

    #[test]
    fn tolerates_odd_token_values() {
        let odd = LINE
            .replace(r#""input_tokens":2"#, r#""input_tokens":null"#)
            .replace(r#""output_tokens":50"#, r#""output_tokens":50.0"#);
        let u = parse_line(&odd).unwrap().event.usage.unwrap();
        assert_eq!((u.input, u.output), (0, 50));
    }
}
