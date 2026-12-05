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
    // The room for the menu makes the window higher than the panel. A move
    // made only for that is undone once the room is gone; a move the panel
    // itself needs is not.
    let grown = ui.get_menu_grown() && ui.get_content_height() > ui.get_panel_height();
    if !grown {
        // The panel is no longer longer than its content: back to its place.
        if let Some((before, _)) = BEFORE_MENU.with(|b| b.take()).filter(|b| b.1 == at) {
            at = before;
        }
    }
    let to = fit_on_screen(at, main_size(ui, win.scale_factor()));
    if grown && to != at {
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

/// The panel's own place: where it was before it moved up for its menu, if
/// it is still where that move left it.
fn home(at: (i32, i32)) -> (i32, i32) {
    BEFORE_MENU.with(|b| b.get()).filter(|b| b.1 == at).map_or(at, |b| b.0)
}

/// Where the panel goes when it changes from `width` to `new_width`: its
/// top-right corner stays, then it is moved sideways inside `area`. Up or
/// down is `fit_main`'s, once the new height is known.
pub fn same_corner(at: (i32, i32), width: i32, new_width: i32, area: Option<Area>) -> (i32, i32) {
    let x = at.0 + width - new_width;
    match area {
        Some((left, _, right, _)) => (x.min(right - new_width).max(left), at.1),
        None => (x, at.1),
    }
}

/// `change` gives the panel another size or layout (Size and Display in the
/// menu): its top-right corner stays where it is, then the panel is kept
/// inside the work area.
///
/// Only the width is used here. The height Slint gives right after the
/// change is not always the final one (a new layout can still grow), and
/// moving the panel up for a height it will not have would lose its place:
/// the content's new height calls `fit_main` (`content-resized`), which
/// moves it up as far as needed.
pub fn keep_corner(ui: &AppWindow, change: impl FnOnce()) {
    let win = ui.window();
    let p = win.position();
    let at = home((p.x, p.y));
    let width = (ui.get_content_width() * win.scale_factor()).round() as i32;
    change();
    forget_menu();
    scale::apply(ui);
    let new_width = (ui.get_content_width() * win.scale_factor()).round() as i32;
    let area = window::work_area_of((at.0 + width - new_width, at.1), main_size(ui, win.scale_factor()));
    let (x, y) = same_corner(at, width, new_width, area);
    win.set_position(PhysicalPosition::new(x, y));
}

/// The panel's own place, as it should be saved: not where it moved up to
/// for its menu. `None` while it is hidden, collapsed or dragged.
pub fn own_place(ui: &AppWindow) -> Option<PhysicalPosition> {
    let win = ui.window();
    if !win.is_visible() || pill::folded() || DRAGGING.with(|d| d.get()) {
        return None;
    }
    let p = win.position();
    let (x, y) = home((p.x, p.y));
    Some(PhysicalPosition::new(x, y))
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
    fn the_top_right_corner_stays() {
        // Standard (360) to Spacious (540) and back, in the middle.
        assert_eq!(same_corner((1000, 100), 360, 540, Some(MAIN)), (820, 100));
        assert_eq!(same_corner((820, 100), 540, 360, Some(MAIN)), (1000, 100));
        // Compact (300) at the left edge: wider, so it is moved right.
        assert_eq!(same_corner((0, 300), 300, 540, Some(MAIN)), (0, 300));
        assert_eq!(same_corner((100, 300), 300, 540, Some(MAIN)), (0, 300));
        // Right edge on the screen's edge: it stays there.
        assert_eq!(same_corner((1620, 0), 300, 540, Some(MAIN)), (1380, 0));
        // A panel partly off the right edge comes back inside.
        assert_eq!(same_corner((1700, 0), 300, 360, Some(MAIN)), (1560, 0));
        // The top never moves here: that is fit_main's, with the new height.
        assert_eq!(same_corner((1560, 900), 360, 360, Some(MAIN)), (1560, 900));
        // On a second monitor left of the first.
        assert_eq!(same_corner((-400, 50), 360, 540, Some((-2560, 0, 0, 1400))), (-580, 50));
        // No monitor known: only the corner.
        assert_eq!(same_corner((10, 10), 360, 300, None), (70, 10));
    }

    #[test]
    fn too_high_for_the_screen_keeps_the_header() {
        assert_eq!(fit((10, 300), (475, 944), (0, 40, 1366, 768)), (10, 40));
    }
}
