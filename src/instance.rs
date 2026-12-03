//! One widget at a time. Starting the exe again brings the running
//! widget forward and the new process ends.
//!
//! One widget per app folder: the names of a mutex and an event come from
//! the app folder's path, so a test run in its own folder
//! (`CLAUDE_USAGE_DIR`) never meets the user's widget.
//!
//! - The first process holds the mutex for its lifetime and waits on the
//!   event in a thread of its own (blocked in the kernel: no polling).
//! - A later process finds the mutex taken, sets the event, allows the
//!   first one to take the foreground, and ends.

use std::path::Path;
use windows::core::HSTRING;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, SetEvent, WaitForSingleObject, INFINITE};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Start {
    /// This is the only widget for its folder.
    First,
    /// Another widget runs; it was asked to show itself.
    Second,
}

/// FNV-1a of the folder's path, case folded (Windows paths).
fn key(dir: &Path) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in dir.to_string_lossy().to_lowercase().trim_end_matches('\\').bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Names of the mutex and the event, in the session's namespace.
fn names(dir: &Path) -> (String, String) {
    let k = key(dir);
    (format!(r"Local\ClaudeUsage-{k}"), format!(r"Local\ClaudeUsage-{k}-show"))
}

/// Claims the app folder. `on_show` runs on the UI thread each time another
/// start asks for the window.
pub fn claim(on_show: fn()) -> Start {
    let dir = claude_usage::app_dir().unwrap_or_default();
    let (mutex_name, event_name) = names(&dir);
    unsafe {
        // Auto-reset: one wake per request. Opened if it exists already.
        let event = CreateEventW(None, false, false, &HSTRING::from(event_name)).ok();
        let mutex = CreateMutexW(None, false, &HSTRING::from(mutex_name));
        let taken = mutex.is_ok() && GetLastError() == ERROR_ALREADY_EXISTS;
        if taken {
            // The running widget may come to the front (this process was
            // started by the user, so it may hand that on).
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            if let Some(e) = event {
                let _ = SetEvent(e);
            }
            return Start::Second;
        }
        // Both handles stay open for the life of the process.
        if let Some(e) = event {
            let raw = e.0 as usize;
            let _ = std::thread::Builder::new()
                .name("show-request".into())
                .spawn(move || loop {
                    if WaitForSingleObject(HANDLE(raw as *mut _), INFINITE) != WAIT_OBJECT_0 {
                        break;
                    }
                    if slint::invoke_from_event_loop(on_show).is_err() {
                        break;
                    }
                });
        }
    }
    Start::First
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_folder_not_its_case() {
        let a = names(Path::new(r"C:\Users\Me\AppData\Local\ClaudeUsage"));
        let b = names(Path::new(r"c:\users\me\appdata\local\claudeusage\"));
        let c = names(Path::new(r"C:\x\target\selftest\setup\appdir"));
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(a.0.starts_with(r"Local\ClaudeUsage-") && a.1.ends_with("-show"));
    }
}
