//! Double-clicks on the panel. They count when the button goes down the second time, as on Windows'
//! own title bars; Slint's `double-clicked` waits until it is up again, about 0.1 s later. UI
//! thread only.

use std::cell::Cell;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;

/// How far apart the two clicks may be, in logical pixels (as Slint).
const NEAR: f32 = 10.0;

thread_local! {
    static LAST: Cell<Option<(Instant, f32, f32)>> = const { Cell::new(None) };
}

/// The left button went down at `(x, y)`: whether that makes a double-click.
pub fn is_second(x: f32, y: f32) -> bool {
    let limit = Duration::from_millis(unsafe { GetDoubleClickTime() } as u64);
    let now = Instant::now();
    let second = LAST.with(|l| l.get()).is_some_and(|(at, lx, ly)| {
        now - at < limit && (x - lx).powi(2) + (y - ly).powi(2) < NEAR * NEAR
    });
    LAST.with(|l| l.set((!second).then_some((now, x, y))));
    second
}

/// The press became a drag: the next one starts over.
pub fn forget() {
    LAST.with(|l| l.set(None));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_press_nearby() {
        assert!(!is_second(50.0, 50.0));
        assert!(is_second(53.0, 48.0));
        // A third press is the first of a new pair.
        assert!(!is_second(50.0, 50.0));
        // Too far away.
        assert!(!is_second(80.0, 50.0));
        forget();
        assert!(!is_second(80.0, 50.0));
    }
}
