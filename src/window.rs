//! Win32 pieces Slint does not offer: dragging a frameless window,
//! placing it in the top-right corner or where it was left,
//! bringing it to the front, saving when Windows ends the session,
//! keeping the windows off the taskbar and out of Alt+Tab, and the
//! console for the command line modes.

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
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, CreateWindowExW, DefWindowProcW, GetWindowLongPtrW, PostMessageW, RegisterClassW,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, SystemParametersInfoW, GWLP_WNDPROC, GWL_EXSTYLE,
    HTCAPTION, HWND_TOP, SPI_GETWORKAREA, STYLESTRUCT, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_ENDSESSION, WM_NCLBUTTONDOWN,
    WM_QUERYENDSESSION, WM_STYLECHANGING, WNDCLASSW, WNDPROC, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW, WS_POPUP,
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
    /// Windows whose messages pass `own_proc` first, with their own window
    /// procedure.
    static WATCHED: RefCell<Vec<(isize, isize)>> = const { RefCell::new(Vec::new()) };
    static ON_END: Cell<Option<fn()>> = const { Cell::new(None) };
    /// The hidden window that owns the panel and the pill.
    static OWNER: Cell<Option<isize>> = const { Cell::new(None) };
}

/// Tray only: the panel and the pill get no taskbar button and stay
/// out of Alt+Tab.
///
/// - Taskbar: every window Slint creates is owned by a hidden window of ours
///   (winit's `with_owner_window`). An owned window never gets a taskbar
///   button, also when it is hidden and shown again, and winit then leaves
///   out `WS_EX_APPWINDOW`. Call this before the first window is created.
/// - Alt+Tab: `tray_only` makes each window a tool window once it exists.
///
/// On an error Slint picks its backend itself (with taskbar buttons).
pub fn select_backend() {
    use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
    let Some(owner) = owner_window() else {
        return;
    };
    let _ = slint::BackendSelector::new()
        .with_winit_window_attributes_hook(move |a| a.with_owner_window(owner))
        .select();
}

/// The owner: a hidden tool window, never shown, alive as long as the
/// process. Created on the UI thread, which owns the windows.
fn owner_window() -> Option<isize> {
    if let Some(h) = OWNER.with(|o| o.get()) {
        return Some(h);
    }
    let hwnd = unsafe {
        let module = GetModuleHandleW(None).ok()?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(owner_proc),
            hInstance: module,
            lpszClassName: windows::core::w!("ClaudeUsageOwner"),
            ..Default::default()
        };
        RegisterClassW(&class);
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            windows::core::w!("ClaudeUsageOwner"),
            windows::core::w!("Claude Usage"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module),
            None,
        )
        .ok()?
    };
    let h = hwnd.0 as isize;
    OWNER.with(|o| o.set(Some(h)));
    Some(h)
}

unsafe extern "system" fn owner_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Makes the window a tool window (not in Alt+Tab) and keeps it one:
/// winit sets the whole extended style again whenever one of its flags
/// changes (always on top, shown or hidden), so `own_proc` puts it back into
/// every new style. False: the window does not exist yet.
pub fn tray_only(window: &slint::Window) -> bool {
    let Some(hwnd) = hwnd(window) else { return false };
    wrap(hwnd);
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let want = tool_style(ex);
        if want != ex {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want as isize);
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, flags);
        }
    }
    true
}

/// An extended style with `WS_EX_TOOLWINDOW` and without `WS_EX_APPWINDOW`
/// (which would bring the taskbar button back).
fn tool_style(ex: u32) -> u32 {
    (ex | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0
}

/// Self-test: whether the window is a tool window, whether it has
/// `WS_EX_APPWINDOW`, and whether the hidden owner owns it.
#[cfg(feature = "selftest")]
pub fn tray_style(window: &slint::Window) -> Option<(bool, bool, bool)> {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindow, GW_OWNER};
    let hwnd = hwnd(window)?;
    let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    let owner = unsafe { GetWindow(hwnd, GW_OWNER) }.ok().map(|h| h.0 as isize);
    Some((
        ex & WS_EX_TOOLWINDOW.0 != 0,
        ex & WS_EX_APPWINDOW.0 != 0,
        owner.is_some() && owner == OWNER.with(|o| o.get()),
    ))
}

/// Calls `save` when Windows is about to end the session (sign-out, restart,
/// shut down): on WM_QUERYENDSESSION, and on WM_ENDSESSION when it does end.
/// winit does not pass these on, so the window's procedure is wrapped. False:
/// the window does not exist yet.
pub fn on_session_end(window: &slint::Window, save: fn()) -> bool {
    let Some(hwnd) = hwnd(window) else { return false };
    ON_END.with(|f| f.set(Some(save)));
    wrap(hwnd);
    true
}

/// Puts `own_proc` in front of the window's own procedure, once.
fn wrap(hwnd: HWND) {
    let key = hwnd.0 as isize;
    if WATCHED.with(|w| w.borrow().iter().any(|(h, _)| *h == key)) {
        return;
    }
    let own = own_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
    let before = unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, own as usize as isize) };
    if before != 0 {
        WATCHED.with(|w| w.borrow_mut().push((key, before)));
    }
}

/// The widget's windows: saving at the session's end, and the tool window
/// style kept (`tray_only`).
unsafe extern "system" fn own_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_QUERYENDSESSION || (msg == WM_ENDSESSION && wparam.0 != 0) {
        if let Some(save) = ON_END.with(|f| f.get()) {
            save();
        }
    }
    if msg == WM_STYLECHANGING && wparam.0 as i32 == GWL_EXSTYLE.0 && lparam.0 != 0 {
        // SAFETY: for WM_STYLECHANGING, lparam points to the styles about to
        // apply, which may be changed here.
        let styles = unsafe { &mut *(lparam.0 as *mut STYLESTRUCT) };
        styles.styleNew = tool_style(styles.styleNew);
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
