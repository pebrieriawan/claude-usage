//! `cache.json`: the daily usage summary kept between runs.
//!
//! Claude Code deletes JSONL files older than `cleanupPeriodDays` (default 30).
//! The summary keeps their numbers, so "All time" never shrinks. It holds
//! dates, model ids, session ids, token counts and times only, no
//! conversation content.
//!
//! ```json
//! {"version":2,"days":{"2026-11-28":{
//!   "models":{"claude-opus-5-5":{"input":15,"output":150,"cache_read":3000,"cache_write":200}},
//!   "messages":42,
//!   "sessions":{"<sessionId>":{"first":1795867200000,"last":1795876200000}}}}}
//! ```
//!
//! On start: load it with `load`, give it to `UsageStore::set_archive`, read
//! the JSONL, then `save` `UsageStore::days()`. See `store::merge_day` for how
//! the two are combined.

use crate::store::Days;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;

pub const FILE_NAME: &str = "cache.json";
/// Name a cache that cannot be read is moved to, so it is not overwritten.
pub const BROKEN_NAME: &str = "cache.broken.json";
/// Bump when the meaning of the numbers changes (for example a parser fix):
/// a cache with another version is ignored and rebuilt from the JSONL.
/// 1: first format. 2: tokens counted per line as `/stats` does, `messages`.
pub const VERSION: u32 = 2;

#[derive(Deserialize)]
struct CacheIn {
    version: u32,
    days: Days,
}

#[derive(Serialize)]
struct CacheOut<'a> {
    version: u32,
    days: &'a Days,
}

/// Reads `cache.json`. Missing file or other version → `None`. A file that
/// cannot be parsed is moved to `cache.broken.json` and `None` is returned.
pub fn load(path: &Path) -> Option<Days> {
    let bytes = std::fs::read(path).ok()?;
    match serde_json::from_slice::<CacheIn>(&bytes) {
        Ok(c) if c.version == VERSION => Some(c.days),
        Ok(_) => None,
        Err(_) => {
            let _ = std::fs::rename(path, path.with_file_name(BROKEN_NAME));
            None
        }
    }
}

/// Writes `cache.json` atomically, creating its folder if needed.
pub fn save(path: &Path, days: &Days) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let bytes = serde_json::to_vec(&CacheOut {
        version: VERSION,
        days,
    })?;
    crate::write_atomic(path, &bytes)
}
