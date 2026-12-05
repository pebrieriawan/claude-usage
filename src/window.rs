//! Win32 pieces Slint does not offer: dragging a frameless window,
//! placing it in the top-right corner or where it was left,
//! bringing it to the front, saving when Windows ends the session,
//! and the console for `--summary`.

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromRect, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, ReleaseCapture, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, DefWindowProcW, PostMessageW, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    SystemParametersInfoW, GWLP_WNDPROC, HTCAPTION, HWND_TOP, SPI_GETWORKAREA, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_ENDSESSION, WM_NCLBUTTONDOWN,
    WM_QUERYENDSESSION, WNDPROC,
};

/// Gap between the window and the screen edges, in logical pixels.
const MARGIN: f32 = 16.0;

pub(crate) fn hwnd(window: &slint::Window) -> Option<HWND> {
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

/// Self-test: one screen with this work area and scale instead of the real
/// ones. Nothing in Windows changes.
#[cfg(feature = "selftest")]
pub type FakeScreen = ((i32, i32, i32, i32), f32);

#[cfg(feature = "selftest")]
thread_local! {
    pub static FAKE_SCREEN: std::cell::Cell<Option<FakeScreen>> = const { std::cell::Cell::new(None) };
}

#[cfg(feature = "selftest")]
fn fake_screen() -> Option<FakeScreen> {
    FAKE_SCREEN.with(|f| f.get())
}

/// The widget's default top-right corner on the primary screen: the
/// work area's corner less the margin. Also returns the screen's scale.
pub fn top_right() -> Option<(i32, i32, f32)> {
    #[cfg(feature = "selftest")]
    if let Some((a, scale)) = fake_screen() {
        let margin = (MARGIN * scale).round() as i32;
        return Some((a.2 - margin, a.1 + margin, scale));
    }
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
        return None;
    }
    let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
    unsafe {
        let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
    }
    let scale = dpi_x as f32 / 96.0;
    let right = area.right - (MARGIN * scale).round() as i32;
    let top = area.top + (MARGIN * scale).round() as i32;
    Some((right, top, scale))
}

/// Whether a window whose top-left corner is at `(x, y)` (physical pixels)
/// would show its header on some screen: a saved position may belong to a
/// monitor that is no longer connected.
pub fn header_on_screen(x: i32, y: i32) -> bool {
    // A point inside the header, near the logo.
    on_screen(x + 40, y + 24)
}

/// Whether the point (physical pixels) is on some monitor.
pub fn on_screen(x: i32, y: i32) -> bool {
    let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL) };
    !monitor.is_invalid()
}

/// Scale factor (DPI / 96) of the monitor nearest to the point. For a
/// window not shown yet, whose own scale factor is still 1.
pub fn scale_at(x: i32, y: i32) -> f32 {
    #[cfg(feature = "selftest")]
    if let Some((_, scale)) = fake_screen() {
        return scale;
    }
    let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
    }
    dpi_x as f32 / 96.0
}

/// Work area (taskbar excluded) of the monitor nearest to the point:
/// left, top, right, bottom in physical pixels.
pub fn work_area_at(x: i32, y: i32) -> Option<(i32, i32, i32, i32)> {
    work_area(unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) })
}

/// Work area of the monitor that shows most of a rectangle, or the nearest.
pub fn work_area_of(pos: (i32, i32), size: (i32, i32)) -> Option<(i32, i32, i32, i32)> {
    let rect = RECT {
        left: pos.0,
        top: pos.1,
        right: pos.0 + size.0,
        bottom: pos.1 + size.1,
    };
    work_area(unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) })
}

fn work_area(monitor: HMONITOR) -> Option<(i32, i32, i32, i32)> {
    #[cfg(feature = "selftest")]
    if let Some((area, _)) = fake_screen() {
        return Some(area);
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let found = unsafe { GetMonitorInfoW(monitor, &mut info) };
    found.as_bool().then(|| {
        let r = info.rcWork;
        (r.left, r.top, r.right, r.bottom)
    })
}

/// Whether the left mouse button is held right now.
pub fn left_button_down() -> bool {
    unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000 != 0 }
}

/// Turns off Windows' own animation when the window is shown or hidden: it
/// would run on top of the widget's. False: the window does not exist yet.
pub fn no_transitions(window: &slint::Window) -> bool {
    let Some(hwnd) = hwnd(window) else { return false };
    let off = windows::core::BOOL(1);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            &off as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&off) as u32,
        );
    }
    true
}

thread_local! {
    /// Windows whose messages pass `session_proc` first, with their own
    /// window procedure.
    static WATCHED: RefCell<Vec<(isize, isize)>> = const { RefCell::new(Vec::new()) };
    static ON_END: Cell<Option<fn()>> = const { Cell::new(None) };
}

/// Calls `save` when Windows is about to end the session (sign-out, restart,
/// shut down): on WM_QUERYENDSESSION, and on WM_ENDSESSION when it does end.
/// winit does not pass these on, so the window's procedure is wrapped. Once
/// per window; false: the window does not exist yet.
pub fn on_session_end(window: &slint::Window, save: fn()) -> bool {
    let Some(hwnd) = hwnd(window) else { return false };
    let key = hwnd.0 as isize;
    ON_END.with(|f| f.set(Some(save)));
    if WATCHED.with(|w| w.borrow().iter().any(|(h, _)| *h == key)) {
        return true;
    }
    let own = session_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
    let before = unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, own as usize as isize) };
    if before != 0 {
        WATCHED.with(|w| w.borrow_mut().push((key, before)));
    }
    true
}

unsafe extern "system" fn session_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_QUERYENDSESSION || (msg == WM_ENDSESSION && wparam.0 != 0) {
        if let Some(save) = ON_END.with(|f| f.get()) {
            save();
        }
    }
    let key = hwnd.0 as isize;
    let before = WATCHED.with(|w| w.borrow().iter().find(|(h, _)| *h == key).map(|(_, p)| *p));
    match before {
        // SAFETY: the value SetWindowLongPtrW returned: the window's own
        // procedure, which stays valid as long as the window.
        Some(p) => unsafe {
            let own: WNDPROC = std::mem::transmute::<isize, WNDPROC>(p);
            CallWindowProcW(own, hwnd, msg, wparam, lparam)
        },
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Puts the window above the widget's other one, without the focus.
pub fn raise(window: &slint::Window) {
    if let Some(hwnd) = hwnd(window) {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        unsafe {
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, flags);
        }
    }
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
