//! Status line bridge: the logic behind `claude-usage-bridge.exe`, the command
//! Claude Code runs as its status line.
//!
//! Claude Code pipes a JSON object to stdin. Its `rate_limits.five_hour` and
//! `rate_limits.seven_day` (each `used_percentage` 0–100 and `resets_at` Unix
//! epoch seconds) are written to `limits.json` atomically, and a short status
//! text is printed. On any error the output is empty and the exit code is 0:
//! the status line must never break Claude Code.
//!
//! `rate_limits` only exists for Pro/Max/Ultra, only after the first response
//! of a session, and a window can disappear once it resets. So a missing
//! window keeps the last known value until its `resets_at` has passed.
//!
//! Chaining: a status line the user had before Connect is
//! stored in the app's `settings.json` (`previous_status_line`). The bridge
//! starts that command first, with the same stdin, in the same kind of shell
//! that started the bridge, and prints its output followed by ` | ` and its
//! own text. A command that takes over 3 s is dropped from the output.

use crate::collector::limits::{self, LimitsFile, WindowFile};
use crate::write_atomic;
use serde_json::Value;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// Set for the chained command, so a bridge it starts does not chain again.
pub const CHAINED_VAR: &str = "CLAUDE_USAGE_BRIDGE_CHAINED";
/// How long the chained command may take.
pub const CHAIN_TIMEOUT: Duration = Duration::from_secs(3);
/// Between the chained command's output and ours.
pub const SEPARATOR: &str = " | ";

/// Entry point of `claude-usage-bridge.exe`. Always returns exit code 0.
pub fn run() -> i32 {
    let mut input = Vec::new();
    let _ = io::stdin().read_to_end(&mut input);
    let dir = crate::app_dir();
    // Started first, so both run at the same time.
    let chained = dir
        .as_deref()
        .and_then(previous_command)
        .and_then(|cmd| Chained::spawn(&cmd, &input));
    let text = String::from_utf8_lossy(&input);
    let ours = dir
        .and_then(|d| our_text(&d, &text))
        .unwrap_or_default();
    let theirs = chained.and_then(|c| c.output(CHAIN_TIMEOUT));
    let out = combine(theirs.as_deref(), &ours);
    let mut stdout = io::stdout().lock();
    let _ = stdout.write_all(&out);
    let _ = stdout.flush();
    0
}

fn our_text(dir: &Path, input: &str) -> Option<String> {
    let path = dir.join(limits::FILE_NAME);
    let now = chrono::Utc::now().timestamp();
    let next = update_limits_file(&path, input, now)?;
    Some(status_text(&next, now))
}

/// The user's previous status line command, stored at Connect. Never the
/// bridge itself, and never inside a chained run.
pub fn previous_command(app_dir: &Path) -> Option<String> {
    if std::env::var_os(CHAINED_VAR).is_some() {
        return None;
    }
    let settings = crate::settings::Settings::load(&app_dir.join(crate::settings::FILE_NAME))?;
    let line = settings.previous_status_line?;
    let cmd = crate::setup::command_of(&line)?.trim();
    (!cmd.is_empty() && !crate::setup::is_bridge_command(cmd)).then(|| cmd.to_string())
}

/// Their output (trailing line breaks removed), then ours on the same line.
pub fn combine(theirs: Option<&[u8]>, ours: &str) -> Vec<u8> {
    let mut theirs = theirs.unwrap_or(&[]);
    while let [rest @ .., b'\n' | b'\r'] = theirs {
        theirs = rest;
    }
    let mut out = theirs.to_vec();
    if !ours.is_empty() {
        if !out.is_empty() {
            out.extend_from_slice(SEPARATOR.as_bytes());
        }
        out.extend_from_slice(ours.as_bytes());
    }
    out
}

/// The kind of shell that started the bridge, so the chained command runs
/// the way Claude Code would run it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Bash,
    PowerShell,
    Cmd,
}

impl Shell {
    pub fn from_exe_name(name: &str) -> Shell {
        let name = name.to_ascii_lowercase();
        let stem = name.strip_suffix(".exe").unwrap_or(&name);
        match stem {
            "bash" | "sh" | "zsh" | "dash" => Shell::Bash,
            "powershell" | "pwsh" => Shell::PowerShell,
            _ => Shell::Cmd,
        }
    }
}

/// The parent process's kind of shell and its full path (`None`: cmd.exe).
pub fn parent_shell() -> (Shell, Option<PathBuf>) {
    match parent_process() {
        Some((pid, name)) => {
            let shell = Shell::from_exe_name(&name);
            let path = (shell != Shell::Cmd).then(|| process_path(pid)).flatten();
            match path {
                Some(p) => (shell, Some(p)),
                None => (Shell::Cmd, None),
            }
        }
        None => (Shell::Cmd, None),
    }
}

/// Runs `cmd` in `shell` (`path`: that shell's exe).
pub fn shell_command(cmd: &str, shell: Shell, path: Option<&Path>) -> Command {
    use std::os::windows::process::CommandExt;
    match (shell, path) {
        (Shell::Bash, Some(p)) => {
            let mut c = Command::new(p);
            c.arg("-c").raw_arg(quote_arg(cmd));
            c
        }
        (Shell::PowerShell, Some(p)) => {
            let mut c = Command::new(p);
            c.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
                .raw_arg(quote_arg(cmd));
            c
        }
        _ => {
            let comspec = std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into());
            let mut c = Command::new(comspec);
            // /S: cmd strips only the outer quotes, the command stays as is.
            c.raw_arg(format!("/D /S /C \"{cmd}\""));
            c
        }
    }
}

/// One argument quoted the way Node (libuv) quotes it, as Claude Code does:
/// in double quotes whenever it holds a space, tab or quote. Rust's own
/// quoting leaves `"C:/x.exe"` (no space) without outer quotes, and Git
/// Bash's runtime then splits it wrongly ("unexpected EOF", 3 Dec 2026).
pub fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_string();
    }
    // Backslashes count only before a quote: there they are doubled, and
    // the quote gets one more.
    let mut out = String::from("\"");
    let mut backslashes = 0;
    for c in arg.chars() {
        if c == '\\' {
            backslashes += 1;
            continue;
        }
        let n = if c == '"' { 2 * backslashes + 1 } else { backslashes };
        out.extend(std::iter::repeat_n('\\', n));
        out.push(c);
        backslashes = 0;
    }
    out.extend(std::iter::repeat_n('\\', 2 * backslashes));
    out.push('"');
    out
}

/// The user's previous status line, running.
pub struct Chained {
    child: Child,
    out: mpsc::Receiver<Vec<u8>>,
}

impl Chained {
    pub fn spawn(cmd: &str, input: &[u8]) -> Option<Chained> {
        let (shell, path) = parent_shell();
        Chained::spawn_in(cmd, input, shell, path.as_deref())
    }

    pub fn spawn_in(cmd: &str, input: &[u8], shell: Shell, path: Option<&Path>) -> Option<Chained> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut child = shell_command(cmd, shell, path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .env(CHAINED_VAR, "1")
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .ok()?;
        // Threads: a command that does not read its stdin, or writes a lot,
        // must not block the bridge.
        let mut stdin = child.stdin.take()?;
        let data = input.to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&data);
        });
        let mut stdout = child.stdout.take()?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = stdout.read_to_end(&mut buf);
            let _ = tx.send(buf);
        });
        Some(Chained { child, out: rx })
    }

    /// Its whole output, or `None` (and the command is stopped) after
    /// `timeout`.
    pub fn output(mut self, timeout: Duration) -> Option<Vec<u8>> {
        match self.out.recv_timeout(timeout) {
            Ok(out) => Some(out),
            Err(_) => {
                let _ = self.child.kill();
                None
            }
        }
    }
}

/// The parent process: id and exe name.
fn parent_process() -> Option<(u32, String)> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let me = std::process::id();
    let mut all = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            let name = String::from_utf16_lossy(&e.szExeFile[..len]);
            all.push((e.th32ProcessID, e.th32ParentProcessID, name));
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    let parent = all.iter().find(|(pid, _, _)| *pid == me)?.1;
    all.into_iter()
        .find(|(pid, _, _)| *pid == parent)
        .map(|(pid, _, name)| (pid, name))
}

/// Full path of a running process's exe.
fn process_path(pid: u32) -> Option<PathBuf> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
    }
}

/// Merges the limits found in `input` into the file at `path` and writes it.
/// Returns the current limits (new or previous), or `None` if there are none.
pub fn update_limits_file(path: &Path, input: &str, now: i64) -> Option<LimitsFile> {
    let prev = limits::read_file(path);
    match merge(prev.as_ref(), input, now) {
        Some(next) => {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let bytes = serde_json::to_vec_pretty(&next).ok()?;
            write_atomic(path, &bytes).ok()?;
            Some(next)
        }
        None => prev,
    }
}

/// Builds the new `limits.json` content from the status line JSON.
///
/// Returns `None` when the input carries no limit data at all (nothing to
/// write: the previous file stays as it is).
pub fn merge(prev: Option<&LimitsFile>, input: &str, now: i64) -> Option<LimitsFile> {
    let (five_hour, seven_day) = parse_rate_limits(input)?;
    if five_hour.is_none() && seven_day.is_none() {
        return None;
    }
    let keep = |old: Option<WindowFile>| old.filter(|w| w.resets_at > now);
    Some(LimitsFile {
        five_hour: five_hour.or_else(|| keep(prev.and_then(|p| p.five_hour))),
        seven_day: seven_day.or_else(|| keep(prev.and_then(|p| p.seven_day))),
        updated_at: now,
    })
}

/// Reads `rate_limits.five_hour` and `rate_limits.seven_day` from the status
/// line JSON. `None` when the JSON is broken or has no `rate_limits`.
pub fn parse_rate_limits(input: &str) -> Option<(Option<WindowFile>, Option<WindowFile>)> {
    // PowerShell pipes add a UTF-8 BOM, which serde_json rejects.
    let input = input.trim_start_matches('\u{feff}');
    let root: Value = serde_json::from_str(input).ok()?;
    let rl = root.get("rate_limits")?;
    Some((
        parse_window(rl.get("five_hour")),
        parse_window(rl.get("seven_day")),
    ))
}

fn parse_window(v: Option<&Value>) -> Option<WindowFile> {
    let v = v?;
    let pct = number(v.get("used_percentage")?)?;
    let resets_at = epoch_secs(v.get("resets_at")?)?;
    if !pct.is_finite() {
        return None;
    }
    Some(WindowFile {
        used_percentage: pct.clamp(0.0, 100.0),
        resets_at,
    })
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Unix seconds from a number (seconds, or milliseconds if very large) or an
/// RFC 3339 string.
fn epoch_secs(v: &Value) -> Option<i64> {
    if let Some(n) = number(v) {
        let secs = if n > 1e11 { n / 1000.0 } else { n };
        return Some(secs as i64);
    }
    let s = v.as_str()?;
    Some(
        chrono::DateTime::parse_from_rfc3339(s.trim())
            .ok()?
            .timestamp(),
    )
}

/// Short text shown in Claude Code's status line, e.g. `Session 12% · Week 40%`.
pub fn status_text(l: &LimitsFile, now: i64) -> String {
    let part = |label: &str, w: Option<WindowFile>| {
        w.filter(|w| w.resets_at > now)
            .map(|w| format!("{label} {}%", w.used_percentage.round() as i64))
    };
    [part("Session", l.five_hour), part("Week", l.seven_day)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_764_800_000;

    fn input(five: Option<(f64, i64)>, seven: Option<(f64, i64)>) -> String {
        let w = |x: Option<(f64, i64)>| match x {
            Some((p, r)) => format!(r#"{{"used_percentage":{p},"resets_at":{r}}}"#),
            None => "null".into(),
        };
        format!(
            r#"{{"model":{{"id":"claude-opus-5-5"}},"rate_limits":{{"five_hour":{},"seven_day":{}}}}}"#,
            w(five),
            w(seven)
        )
    }

    #[test]
    fn reads_both_windows() {
        let l = merge(
            None,
            &input(Some((12.4, NOW + 3600)), Some((40.0, NOW + 86400))),
            NOW,
        )
        .unwrap();
        assert_eq!(l.five_hour.unwrap().used_percentage, 12.4);
        assert_eq!(l.seven_day.unwrap().resets_at, NOW + 86400);
        assert_eq!(l.updated_at, NOW);
        assert_eq!(status_text(&l, NOW), "Session 12% · Week 40%");
    }

    #[test]
    fn no_rate_limits_writes_nothing() {
        assert!(merge(None, r#"{"model":{"id":"x"}}"#, NOW).is_none());
        assert!(merge(None, "not json", NOW).is_none());
        assert!(merge(None, "", NOW).is_none());
        assert!(merge(None, &input(None, None), NOW).is_none());
    }

    #[test]
    fn missing_window_keeps_previous_until_reset() {
        let prev = merge(
            None,
            &input(Some((50.0, NOW + 60)), Some((30.0, NOW + 1000))),
            NOW,
        )
        .unwrap();
        // Session window missing, still before its reset: keep it.
        let l = merge(
            Some(&prev),
            &input(None, Some((31.0, NOW + 1000))),
            NOW + 10,
        )
        .unwrap();
        assert_eq!(l.five_hour.unwrap().used_percentage, 50.0);
        assert_eq!(l.seven_day.unwrap().used_percentage, 31.0);
        // After the reset time it is dropped.
        let l = merge(
            Some(&prev),
            &input(None, Some((31.0, NOW + 1000))),
            NOW + 61,
        )
        .unwrap();
        assert!(l.five_hour.is_none());
        assert_eq!(status_text(&l, NOW + 61), "Week 31%");
    }

    #[test]
    fn tolerant_value_types() {
        let s = r#"{"rate_limits":{"five_hour":{"used_percentage":"7","resets_at":"2025-12-03T23:00:00Z"},"seven_day":{"used_percentage":150,"resets_at":1764800000000}}}"#;
        let (five, seven) = parse_rate_limits(s).unwrap();
        let five = five.unwrap();
        assert_eq!(five.used_percentage, 7.0);
        assert_eq!(five.resets_at, 1_764_802_800);
        let seven = seven.unwrap();
        assert_eq!(seven.used_percentage, 100.0);
        assert_eq!(seven.resets_at, NOW);
        // Leading BOM (PowerShell pipes) is accepted.
        let bom = format!("\u{feff}{}", input(Some((5.0, NOW + 60)), None));
        assert_eq!(
            parse_rate_limits(&bom).unwrap().0.unwrap().used_percentage,
            5.0
        );
        // Missing fields → that window is ignored.
        let s = r#"{"rate_limits":{"five_hour":{"used_percentage":5}}}"#;
        assert_eq!(parse_rate_limits(s), Some((None, None)));
    }

    #[test]
    fn combine_outputs() {
        assert_eq!(combine(None, "Session 1%"), b"Session 1%");
        assert_eq!(combine(Some(b"old\r\n"), "Session 1%"), b"old | Session 1%");
        assert_eq!(combine(Some(b"line1\nline2\n"), "S"), b"line1\nline2 | S");
        assert_eq!(combine(Some(b"old\n"), ""), b"old");
        assert_eq!(combine(Some(b"\n"), ""), b"");
    }

    #[test]
    fn quotes_like_node() {
        assert_eq!(quote_arg("echo"), "echo");
        assert_eq!(quote_arg(""), r#""""#);
        assert_eq!(quote_arg("echo hi"), r#""echo hi""#);
        assert_eq!(quote_arg(r#""C:/x.exe""#), r#""\"C:/x.exe\"""#);
        assert_eq!(quote_arg(r#"a\"b"#), r#""a\\\"b""#);
        assert_eq!(quote_arg(r"C:\dir x\"), r#""C:\dir x\\""#);
        assert_eq!(quote_arg(r"a\b c"), r#""a\b c""#);
    }

    #[test]
    fn chained_command_in_git_bash() {
        let Some(base) = std::env::var_os("ProgramFiles") else { return };
        let bash = PathBuf::from(base).join(r"Git\bin\bash.exe");
        if !bash.exists() {
            return;
        }
        // Quoted words, as a status line command may have.
        let cmd = r#""echo" OLD-STATUS"#;
        let c = Chained::spawn_in(cmd, b"", Shell::Bash, Some(&bash)).unwrap();
        let out = c.output(Duration::from_secs(10)).unwrap();
        assert_eq!(String::from_utf8_lossy(&out).trim_end(), "OLD-STATUS");
        // No space at all: Rust's own quoting would make bash fail here.
        let c = Chained::spawn_in(r#""pwd""#, b"", Shell::Bash, Some(&bash)).unwrap();
        let out = c.output(Duration::from_secs(10)).unwrap();
        assert!(!out.trim_ascii().is_empty(), "bash split the quoted command");
    }

    #[test]
    fn shell_kinds() {
        assert_eq!(Shell::from_exe_name("bash.exe"), Shell::Bash);
        assert_eq!(Shell::from_exe_name("SH.EXE"), Shell::Bash);
        assert_eq!(Shell::from_exe_name("pwsh.exe"), Shell::PowerShell);
        assert_eq!(Shell::from_exe_name("powershell.exe"), Shell::PowerShell);
        assert_eq!(Shell::from_exe_name("cmd.exe"), Shell::Cmd);
        assert_eq!(Shell::from_exe_name("node.exe"), Shell::Cmd);
    }

    #[test]
    fn chained_command_in_cmd() {
        let c = Chained::spawn_in("echo OLD-STATUS", b"{}", Shell::Cmd, None).unwrap();
        let out = c.output(CHAIN_TIMEOUT).unwrap();
        assert_eq!(String::from_utf8_lossy(&out).trim_end(), "OLD-STATUS");
        // The chained command sees its stdin and the guard variable.
        let c = Chained::spawn_in("findstr rate & echo %CLAUDE_USAGE_BRIDGE_CHAINED%", b"{\"rate\":1}\r\n", Shell::Cmd, None).unwrap();
        let out = String::from_utf8_lossy(&c.output(CHAIN_TIMEOUT).unwrap()).to_string();
        assert!(out.contains("{\"rate\":1}"), "{out}");
        assert!(out.trim_end().ends_with('1'), "{out}");
    }

    #[test]
    fn slow_chained_command_is_dropped() {
        let t = std::time::Instant::now();
        let c = Chained::spawn_in(
            "powershell -NoProfile -Command Start-Sleep 5 & echo late",
            b"",
            Shell::Cmd,
            None,
        )
        .unwrap();
        assert_eq!(c.output(Duration::from_millis(300)), None);
        assert!(t.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn previous_command_from_app_settings() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(previous_command(dir.path()), None);
        let mut s = crate::settings::Settings::default();
        s.previous_status_line = Some(serde_json::json!({"type":"command","command":"echo hi"}));
        s.save(&dir.path().join(crate::settings::FILE_NAME)).unwrap();
        if std::env::var_os(CHAINED_VAR).is_none() {
            assert_eq!(previous_command(dir.path()).as_deref(), Some("echo hi"));
        }
        // Never the bridge itself.
        s.previous_status_line = Some(serde_json::json!({"command":"\"C:/x/claude-usage-bridge.exe\""}));
        s.save(&dir.path().join(crate::settings::FILE_NAME)).unwrap();
        assert_eq!(previous_command(dir.path()), None);
    }
}
