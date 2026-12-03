//! Win32 pieces Slint does not offer: dragging a frameless window,
//! placing it in the top-right corner or where it was left,
//! bringing it to the front, and the console for `--summary`.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    MonitorFromPoint, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, ReleaseCapture, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SetForegroundWindow, SystemParametersInfoW, HTCAPTION, SPI_GETWORKAREA,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_NCLBUTTONDOWN,
};

/// Gap between the window and the screen edges, in logical pixels.
const MARGIN: f32 = 16.0;

fn hwnd(window: &slint::Window) -> Option<HWND> {
    let handle = window.window_handle();
    match handle.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
        _ => None,
    }
}

/// Starts a native window move, as if the user pressed on a title bar.
/// Call it while the left button is held; Windows ends the move on release.
/// `at` is the pointer position in the window.
pub fn start_drag(window: &slint::Window, at: slint::LogicalPosition) {
    let Some(hwnd) = hwnd(window) else { return };
    // Windows' move loop swallows the button release, so Slint would still
    // see the button held and spend the next click on releasing it.
    window.dispatch_event(slint::platform::WindowEvent::PointerReleased {
        position: at,
        button: slint::platform::PointerEventButton::Left,
    });
    unsafe {
        let _ = ReleaseCapture();
        let _ = PostMessageW(
            Some(hwnd),
            WM_NCLBUTTONDOWN,
            WPARAM(HTCAPTION as usize),
            LPARAM(0),
        );
    }
}

/// Moves `window` (`width` logical pixels wide) to the top-right corner of
/// the primary screen's work area (taskbar excluded).
///
/// Call it right after `show()`: Slint creates the native window once the
/// event loop runs and applies the position then. Before `show()` it is
/// ignored, and until the window exists its scale factor is still 1, so the
/// scale comes from the primary monitor's DPI.
pub fn move_to_top_right(window: &slint::Window, width: f32) {
    let mut area = RECT::default();
    let found = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut area as *mut RECT as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if found.is_err() {
        return;
    }
    let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
    unsafe {
        let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
    }
    let scale = dpi_x as f32 / 96.0;
    let x = area.right - ((width + MARGIN) * scale).round() as i32;
    let y = area.top + (MARGIN * scale).round() as i32;
    window.set_position(slint::PhysicalPosition::new(x, y));
}

/// Whether a window whose top-left corner is at `(x, y)` (physical pixels)
/// would show its header on some screen: a saved position may belong to a
/// monitor that is no longer connected.
pub fn header_on_screen(x: i32, y: i32) -> bool {
    // A point inside the header, near the logo.
    let p = POINT {
        x: x + 40,
        y: y + 24,
    };
    let monitor = unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONULL) };
    !monitor.is_invalid()
}

/// Whether the left mouse button is held right now.
pub fn left_button_down() -> bool {
    unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000 != 0 }
}

/// Puts the window in front and gives it the focus (tray "Show").
pub fn bring_to_front(window: &slint::Window) {
    if let Some(hwnd) = hwnd(window) {
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

/// The widget is a GUI exe, so it has no console of its own. For command
/// line modes, write to the console of the shell that started it.
pub fn attach_parent_console() {
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}
