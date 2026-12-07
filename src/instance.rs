//! One widget at a time. Starting the exe again brings the running
//! widget forward and the new process ends. `--quit` asks the running
//! widget to save and exit (the installer and the uninstaller).
//!
//! One widget per app folder: the names of a mutex and two events come from
//! the app folder's path, so a test run in its own folder
//! (`CLAUDE_USAGE_DIR`) never meets the user's widget.
//!
//! - The first process owns the mutex for its lifetime and waits on both
//!   events in a thread of its own (blocked in the kernel: no polling).
//!   When it ends, Windows releases the mutex (abandoned).
//! - A later process finds the mutex taken, sets the "show" event, allows the
//!   first one to take the foreground, and ends.
//! - `--quit` sets the "quit" event and waits for the mutex. Widgets older
//!   than version 1.0 own no mutex and have no "quit" event: `quit` says so,
//!   and the installer leaves them to Windows' Restart Manager.

use std::path::Path;
use std::time::Duration;
use windows::core::HSTRING;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, OpenMutexW, ReleaseMutex, SetEvent, WaitForMultipleObjects,
    WaitForSingleObject,
    EVENT_MODIFY_STATE, INFINITE, SYNCHRONIZATION_SYNCHRONIZE,
};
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

/// Names of the mutex and the events, in the session's namespace.
#[derive(Debug, PartialEq)]
struct Names {
    mutex: String,
    show: String,
    quit: String,
}

fn names(dir: &Path) -> Names {
    let mutex = format!(r"Local\ClaudeUsage-{}", key(dir));
    Names {
        show: format!("{mutex}-show"),
        quit: format!("{mutex}-quit"),
        mutex,
    }
}

fn app_names() -> Names {
    names(&claude_usage::app_dir().unwrap_or_default())
}

/// Claims the app folder. `on_show` runs on the UI thread each time another
/// start asks for the widget, `on_quit` when `--quit` asks it to end.
pub fn claim(on_show: fn(), on_quit: fn()) -> Start {
    let n = app_names();
    unsafe {
        // Auto-reset: one wake per request. Opened if it exists already.
        let show = CreateEventW(None, false, false, &HSTRING::from(n.show)).ok();
        // Owned by this thread, the UI thread, until the process ends. Only
        // the first caller gets to own it.
        let mutex = CreateMutexW(None, true, &HSTRING::from(n.mutex));
        let taken = mutex.is_ok() && GetLastError() == ERROR_ALREADY_EXISTS;
        if taken {
            // The running widget may come to the front (this process was
            // started by the user, so it may hand that on).
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            if let Some(e) = show {
                let _ = SetEvent(e);
            }
            return Start::Second;
        }
        let quit = CreateEventW(None, false, false, &HSTRING::from(n.quit)).ok();
        // The handles stay open for the life of the process.
        if let (Some(show), Some(quit)) = (show, quit) {
            let raw = [show.0 as usize, quit.0 as usize];
            let _ = std::thread::Builder::new()
                .name("show-request".into())
                .spawn(move || loop {
                    let handles = raw.map(|h| HANDLE(h as *mut _));
                    let r = WaitForMultipleObjects(&handles, false, INFINITE);
                    let on: fn() = if r == WAIT_OBJECT_0 {
                        on_show
                    } else if r.0 == WAIT_OBJECT_0.0 + 1 {
                        on_quit
                    } else {
                        break;
                    };
                    if slint::invoke_from_event_loop(on).is_err() {
                        break;
                    }
                });
        }
    }
    Start::First
}

/// What `quit` found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quit {
    /// No widget runs for this app folder.
    NotRunning,
    /// The widget saved and ended.
    Ended,
    /// A widget runs that does not know `--quit` (before version 1.0).
    TooOld,
    /// It was asked, but still runs after `wait`.
    StillRunning,
}

impl Quit {
    /// The exit code of `--quit` (the installer reads it).
    pub fn code(self) -> i32 {
        match self {
            Quit::NotRunning | Quit::Ended => 0,
            Quit::TooOld => 3,
            Quit::StillRunning => 4,
        }
    }
}

/// Asks the widget of this app folder to save and end, and waits up to
/// `wait` until it has.
pub fn quit(wait: Duration) -> Quit {
    let n = app_names();
    unsafe {
        let Ok(mutex) = OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(n.mutex)) else {
            return Quit::NotRunning;
        };
        let result = match OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(n.quit)) {
            Err(_) => Quit::TooOld,
            Ok(event) => {
                let _ = SetEvent(event);
                let _ = CloseHandle(event);
                let ms = wait.as_millis().min(u32::MAX as u128) as u32;
                let r = WaitForSingleObject(mutex, ms);
                if r == WAIT_ABANDONED || r == WAIT_OBJECT_0 {
                    // This process owns it now: let go at once, for the
                    // next widget.
                    let _ = ReleaseMutex(mutex);
                    Quit::Ended
                } else {
                    Quit::StillRunning
                }
            }
        };
        let _ = CloseHandle(mutex);
        result
    }
}

/// Self-test: stands in for a widget older than 1.0 in `dir`, whose mutex
/// nobody owns and which has no "quit" event. Close the handle to end it.
#[cfg(feature = "selftest")]
pub fn old_widget(dir: &Path) -> Option<HANDLE> {
    unsafe { CreateMutexW(None, false, &HSTRING::from(names(dir).mutex)).ok() }
}

/// Self-test: ends `old_widget`.
#[cfg(feature = "selftest")]
pub fn end_old_widget(h: HANDLE) {
    unsafe {
        let _ = CloseHandle(h);
    }
}

/// Whether a widget runs for this app folder.
pub fn running() -> bool {
    let n = app_names();
    unsafe {
        match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &HSTRING::from(n.mutex)) {
            Ok(m) => {
                let _ = CloseHandle(m);
                true
            }
            Err(_) => false,
        }
    }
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
        assert!(a.mutex.starts_with(r"Local\ClaudeUsage-") && a.show.ends_with("-show"));
        assert_eq!(a.quit, format!("{}-quit", a.mutex));
    }
}
