//! The subscription's name for the footer, from Claude Code's
//! `.claude.json`:
//!
//! ```json
//! {"oauthAccount":{"organizationType":"claude_pro"}}
//! ```
//!
//! Only this field is kept; everything else in the file is skipped while
//! parsing. It is not an official API: an unknown value gives no text.

use serde::Deserialize;
use std::path::Path;

pub const FILE_NAME: &str = ".claude.json";

#[derive(Deserialize)]
struct File {
    #[serde(rename = "oauthAccount")]
    account: Option<Account>,
}

#[derive(Deserialize)]
struct Account {
    #[serde(rename = "organizationType")]
    organization_type: Option<String>,
}

/// `Pro plan`, or empty when the file names no plan (signed out). `None`: the
/// file is missing, or caught half-written.
pub fn read(path: &Path) -> Option<String> {
    let file: File = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let kind = file.account.and_then(|a| a.organization_type);
    Some(kind.as_deref().map(label).unwrap_or_default())
}

/// `claude_pro` → `Pro plan`; empty for anything not of that form.
fn label(kind: &str) -> String {
    let name = kind.strip_prefix("claude_").unwrap_or_default();
    let mut chars = name.chars();
    match chars.next() {
        Some(c) => format!("{}{} plan", c.to_ascii_uppercase(), chars.as_str().replace('_', " ")),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_the_plan() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        assert_eq!(read(&path), None, "missing file");
        for (text, want) in [
            (r#"{"a":[1],"oauthAccount":{"b":{},"organizationType":"claude_pro"}}"#, Some("Pro plan")),
            (r#"{"oauthAccount":{"organizationType":"claude_max"}}"#, Some("Max plan")),
            (r#"{"oauthAccount":{"organizationType":"other"}}"#, Some("")),
            (r#"{"oauthAccount":{"organizationType":null}}"#, Some("")),
            (r#"{"oauthAccount":{}}"#, Some("")),
            ("{}", Some("")),
            (r#"{"oauthAccount":{"organi"#, None),
        ] {
            std::fs::write(&path, text).unwrap();
            assert_eq!(read(&path).as_deref(), want, "{text}");
        }
    }
}
