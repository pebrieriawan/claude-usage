//! Keeps the widget on the screen: the panel and the pill always stay inside
//! the work area (taskbar excluded) of their monitor. Physical pixels; each
//! monitor's own scale. Checked when the panel opens, at the end of a drag,
//! when its height changes, and when the monitors or the taskbar change.
//! UI thread only.

use crate::{pill, scale, window, AppWindow};
use slint::{ComponentHandle, PhysicalPosition};
use std::cell::Cell;
use std::time::Duration;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, RegisterClassW, SPI_SETWORKAREA, WINDOW_EX_STYLE, WM_DISPLAYCHANGE,
    WM_POWERBROADCAST, WM_SETTINGCHANGE, WM_TIMECHANGE, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

/// left, top, right, bottom.
pub type Area = (i32, i32, i32, i32);

thread_local! {
    /// Windows is moving one of the windows with the mouse.
    static DRAGGING: Cell<bool> = const { Cell::new(false) };
    /// Where the panel was before it moved up for its menu, and where to.
    static BEFORE_MENU: Cell<Option<((i32, i32), (i32, i32))>> = const { Cell::new(None) };
    /// The hidden window of `watch_screens`.
    static SCREENS: Cell<Option<HWND>> = const { Cell::new(None) };
}

/// Where a window of `size` goes so it stays inside `area`, as close to
/// `pos` as possible. One that is too big keeps its top-left corner (the
/// header) inside.
pub fn fit(pos: (i32, i32), size: (i32, i32), area: Area) -> (i32, i32) {
    let (left, top, right, bottom) = area;
    (
        pos.0.min(right - size.0).max(left),
        pos.1.min(bottom - size.1).max(top),
    )
}

/// `fit` inside the monitor that shows most of the rectangle.
fn fit_on_screen(pos: (i32, i32), size: (i32, i32)) -> (i32, i32) {
    match window::work_area_of(pos, size) {
        Some(area) => fit(pos, size, area),
        None => pos,
    }
}

/// Physical size of the main window at `scale` (src/scale.rs), from its
/// content (known before the window is shown).
pub fn main_size(ui: &AppWindow, scale: f32) -> (i32, i32) {
    (
        (ui.get_content_width() * scale).round() as i32,
        (ui.get_content_height() * scale).round() as i32,
    )
}

/// Where the main window goes for a saved position (its own window may not
/// exist yet).
pub fn main_start(ui: &AppWindow, x: i32, y: i32) -> PhysicalPosition {
    let (x, y) = fit_on_screen((x, y), main_size(ui, scale::at(x, y)));
    PhysicalPosition::new(x, y)
}

/// Where the main window goes when the pill, whose top-right corner is
/// `corner`, opens: that corner, kept inside the pill's monitor.
pub fn main_at_pill(ui: &AppWindow, corner: (i32, i32)) -> PhysicalPosition {
    let inside = (corner.0 - 1, corner.1 + 1);
    let size = main_size(ui, scale::at(inside.0, inside.1));
    let mut pos = (corner.0 - size.0, corner.1);
    if let Some(area) = window::work_area_at(inside.0, inside.1) {
        pos = fit(pos, size, area);
    }
    PhysicalPosition::new(pos.0, pos.1)
}

/// The main window in its default place: the top-right corner.
pub fn main_default(ui: &AppWindow) -> Option<PhysicalPosition> {
    let (right, top, _) = window::top_right()?;
    let size = main_size(ui, scale::at(right, top));
    Some(PhysicalPosition::new(right - size.0, top))
}

/// Gives the main window its size and moves it back inside its monitor, if it
/// is shown.
pub fn fit_main(ui: &AppWindow) {
    let win = ui.window();
    if !win.is_visible() || pill::folded() || DRAGGING.with(|d| d.get()) {
        return;
    }
    scale::apply(ui);
    let p = win.position();
    let mut at = (p.x, p.y);
    if !ui.get_menu_grown() {
        // The panel is no longer longer than its content: back to its place.
        if let Some((before, _)) = BEFORE_MENU.with(|b| b.take()).filter(|b| b.1 == at) {
            at = before;
        }
    }
    let to = fit_on_screen(at, main_size(ui, win.scale_factor()));
    if ui.get_menu_grown() && to != at {
        let before = BEFORE_MENU.with(|b| b.get()).map_or(at, |b| b.0);
        BEFORE_MENU.with(|b| b.set(Some((before, to))));
    }
    if to != (p.x, p.y) {
        win.set_position(PhysicalPosition::new(to.0, to.1));
    }
}

/// The panel was put somewhere else: that is its place now.
pub fn forget_menu() {
    BEFORE_MENU.with(|b| b.set(None));
}

/// The pill's top-right corner, moved so the pill (`size`) is inside its
/// monitor.
pub fn fit_corner(corner: (i32, i32), size: (i32, i32)) -> (i32, i32) {
    let (x, y) = fit_on_screen((corner.0 - size.0, corner.1), size);
    (x + size.0, y)
}

/// Whichever of the two is shown.
pub fn fit_shown() {
    if DRAGGING.with(|d| d.get()) {
        return;
    }
    if pill::folded() {
        pill::fit();
    } else if let Some(ui) = crate::ui() {
        fit_main(&ui);
    }
}

/// Windows moves a window while the button is held. Once it is released,
/// the window goes back inside the screen and `save` keeps its place.
pub fn after_drag(save: fn()) {
    DRAGGING.with(|d| d.set(true));
    let timer = std::rc::Rc::new(slint::Timer::default());
    let keep = timer.clone();
    let released = Cell::new(false);
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(50), move || {
        if window::left_button_down() {
            released.set(false);
            return;
        }
        // One more round, so Windows' own move has really ended.
        if !released.replace(true) {
            return;
        }
        DRAGGING.with(|d| d.set(false));
        forget_menu();
        fit_shown();
        save();
        keep.stop();
    });
}

/// Monitors, resolution, scale or taskbar changed. Windows moves windows
/// itself for a moment afterwards, so it is checked again.
fn screens_changed() {
    fit_shown();
    for ms in [300, 1500] {
        slint::Timer::single_shot(Duration::from_millis(ms), fit_shown);
    }
}

unsafe extern "system" fn messages(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // Back to the event loop first: these can arrive in the middle of a
    // call into Windows.
    if msg == WM_DISPLAYCHANGE || (msg == WM_SETTINGCHANGE && w.0 as u32 == SPI_SETWORKAREA.0) {
        let _ = slint::invoke_from_event_loop(screens_changed);
    }
    // The clock was set, or the computer woke up: texts that depend on the
    // time may be old.
    if msg == WM_TIMECHANGE || msg == WM_POWERBROADCAST {
        let _ = slint::invoke_from_event_loop(|| {
            crate::app::with_app(crate::app::App::wake);
        });
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

/// Creates a hidden window that Windows tells about changed screens. Not a
/// message-only window: those get no broadcasts.
pub fn watch_screens() {
    let hwnd = screens_hwnd();
    SCREENS.with(|s| s.set(hwnd));
}

#[cfg(feature = "selftest")]
pub fn screens_window() -> Option<HWND> {
    SCREENS.with(|s| s.get())
}

fn screens_hwnd() -> Option<HWND> {
    unsafe {
        let module = GetModuleHandleW(None).ok()?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(messages),
            hInstance: module,
            lpszClassName: w!("ClaudeUsageScreens"),
            ..Default::default()
        };
        RegisterClassW(&class);
        CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0),
            w!("ClaudeUsageScreens"),
            w!(""),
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
        .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANEL: (i32, i32) = (475, 944);
    /// 1920 × 1080 with a 60 px taskbar at the bottom.
    const MAIN: Area = (0, 0, 1920, 1020);

    #[test]
    fn inside_stays() {
        assert_eq!(fit((100, 50), PANEL, MAIN), (100, 50));
    }

    #[test]
    fn every_edge() {
        assert_eq!(fit((1800, 10), PANEL, MAIN), (1445, 10));
        assert_eq!(fit((-300, 10), PANEL, MAIN), (0, 10));
        assert_eq!(fit((10, 900), PANEL, MAIN), (10, 76));
        assert_eq!(fit((10, -40), PANEL, MAIN), (10, 0));
    }

    #[test]
    fn second_monitor_left_of_the_first() {
        let left = (-2560, -200, 0, 1200);
        assert_eq!(fit((-100, 1100), PANEL, left), (-475, 256));
        assert_eq!(fit((-3000, -500), PANEL, left), (-2560, -200));
    }

    #[test]
    fn too_high_for_the_screen_keeps_the_header() {
        assert_eq!(fit((10, 300), (475, 944), (0, 40, 1366, 768)), (10, 40));
    }
}
